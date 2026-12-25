use rusqlite::{OptionalExtension, Row, params};
use serde::Serialize;

use super::{Database, DbError, DbResult, NewArticle};
use crate::kinds::vulns::is_watched;
use crate::kinds::{SourceKind, VULN};

/// Source à enregistrer. Les adresses sont supposées déjà validées
/// (http(s), pas d'adresse interne) par l'appelant.
#[derive(Debug, Clone)]
pub struct NewSource {
    /// Adresse du flux, ou de la page pour une page suivie.
    pub feed_url: String,
    pub site_url: Option<String>,
    pub title: String,
    pub category_id: Option<i64>,
    /// Sélecteur CSS des liens d'articles : `Some` pour une page suivie.
    pub link_selector: Option<String>,
}

impl NewSource {
    fn kind(&self) -> &'static str {
        if self.link_selector.is_some() {
            crate::kinds::PAGE
        } else {
            crate::kinds::FEED
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub id: i64,
    pub feed_url: String,
    pub site_url: Option<String>,
    pub title: String,
    pub category_id: Option<i64>,
    pub last_fetched_at: Option<i64>,
    pub last_error: Option<String>,
    pub created_at: i64,
    /// Intervalle d'actualisation propre à la source, en minutes.
    pub refresh_interval_minutes: Option<i64>,
    /// Échecs d'affilée ; remis à zéro au premier succès.
    pub consecutive_failures: i64,
    /// « feed » (flux), « page » (page web suivie) ou « vuln » (base de
    /// vulnérabilités).
    pub kind: String,
    /// Sélecteur CSS des liens d'articles d'une page suivie.
    pub link_selector: Option<String>,
    /// Les nouveaux articles de la source sont notifiés.
    pub notify: bool,
    /// Adresse vers laquelle le site renvoie pour de bon, à adopter.
    pub moved_to: Option<String>,
    /// Les articles de la source sont chargés en entier dès leur ouverture.
    pub load_full: bool,
}

/// Adresse du flux et validateurs de la dernière réponse.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FetchState {
    pub feed_url: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    /// Le site a demandé de ne pas revenir avant cette date (secondes Unix).
    pub retry_after_until: Option<i64>,
    pub kind: String,
    pub link_selector: Option<String>,
    /// Aucun article de cette source n'a encore été enregistré.
    pub is_new: bool,
    /// Empreinte du dernier contenu reçu et entièrement enregistré.
    pub body_hash: Option<String>,
}

const SOURCE_COLUMNS: &str =
    "id, feed_url, site_url, title, category_id, last_fetched_at, last_error, created_at,
     refresh_interval_minutes, consecutive_failures, kind, link_selector, notify,
     CASE WHEN moved_seen_at IS NULL THEN moved_to END, load_full";

fn source_from_row(row: &Row<'_>) -> rusqlite::Result<Source> {
    let feed_url: String = row.get(1)?;
    let kind: String = row.get(10)?;
    let link_selector: Option<String> = row.get(11)?;
    let is_vuln = matches!(
        SourceKind::from_db(&kind, link_selector.as_deref(), &feed_url),
        Ok(SourceKind::Vuln(_))
    );
    Ok(Source {
        id: row.get(0)?,
        feed_url,
        site_url: row.get(2)?,
        title: row.get(3)?,
        category_id: row.get(4)?,
        last_fetched_at: row.get(5)?,
        last_error: row.get(6)?,
        created_at: row.get(7)?,
        refresh_interval_minutes: row.get(8)?,
        consecutive_failures: row.get(9)?,
        kind: if is_vuln { VULN.to_owned() } else { kind },
        link_selector,
        notify: row.get(12)?,
        moved_to: row.get(13)?,
        load_full: row.get(14)?,
    })
}

/// Deux sources ne peuvent pas avoir la même adresse.
pub(super) fn already_exists(e: rusqlite::Error) -> DbError {
    match &e {
        // Seule l'unicité de feed_url : une catégorie inconnue (clé étrangère)
        // reste une erreur SQLite ordinaire.
        rusqlite::Error::SqliteFailure(err, _)
            if err.extended_code.get() == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE =>
        {
            DbError::SourceAlreadyExists
        }
        _ => e.into(),
    }
}

impl Database {
    /// Enregistre une source et renvoie son identifiant.
    /// Échoue si une source a déjà la même adresse de flux.
    pub fn insert_source(&self, source: &NewSource, now: i64) -> DbResult<i64> {
        self.conn
            .prepare_cached(
                "INSERT INTO sources (feed_url, site_url, title, category_id, created_at,
                                      kind, link_selector, is_vuln)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?
            .execute(params![
                source.feed_url,
                source.site_url,
                source.title,
                source.category_id,
                now,
                source.kind(),
                source.link_selector,
                is_watched(&source.feed_url)
            ])
            .map_err(already_exists)?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn get_source(&self, id: i64) -> DbResult<Option<Source>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {SOURCE_COLUMNS} FROM sources WHERE id = ?1"
            ))?
            .query_row(params![id], source_from_row)
            .optional()?)
    }

    /// Toutes les sources, par titre.
    pub fn list_sources(&self) -> DbResult<Vec<Source>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {SOURCE_COLUMNS} FROM sources ORDER BY title COLLATE NOCASE, id"
        ))?;
        let rows = stmt.query_map([], source_from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Note le résultat d'un passage sur la source : `error` à `None` efface
    /// l'erreur précédente.
    pub fn record_fetch(&self, source_id: i64, at: i64, error: Option<&str>) -> DbResult<()> {
        self.conn
            .prepare_cached(
                "UPDATE sources SET last_fetched_at = ?2, last_error = ?3 WHERE id = ?1",
            )?
            .execute(params![source_id, at, error])?;
        Ok(())
    }

    /// Identifiants de toutes les sources.
    pub fn source_ids(&self) -> DbResult<Vec<i64>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT id FROM sources ORDER BY id")?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Ce qu'il faut pour aller chercher le flux d'une source.
    pub fn fetch_state(&self, source_id: i64) -> DbResult<Option<FetchState>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT feed_url, etag, last_modified, retry_after_until, kind, link_selector,
                        NOT EXISTS (SELECT 1 FROM articles WHERE source_id = ?1)
                        AND NOT EXISTS (SELECT 1 FROM purged_articles WHERE source_id = ?1),
                        body_hash
                 FROM sources WHERE id = ?1",
            )?
            .query_row(params![source_id], |row| {
                Ok(FetchState {
                    feed_url: row.get(0)?,
                    etag: row.get(1)?,
                    last_modified: row.get(2)?,
                    retry_after_until: row.get(3)?,
                    kind: row.get(4)?,
                    link_selector: row.get(5)?,
                    is_new: row.get(6)?,
                    body_hash: row.get(7)?,
                })
            })
            .optional()?)
    }

    /// Passage réussi : l'erreur et l'attente sont effacées. Les validateurs ne
    /// sont remplacés que si le serveur en a renvoyé de nouveaux (`Some`).
    pub fn record_fetch_success(
        &self,
        source_id: i64,
        at: i64,
        validators: Option<(Option<&str>, Option<&str>)>,
    ) -> DbResult<()> {
        match validators {
            Some((etag, last_modified)) => self
                .conn
                .prepare_cached(
                    "UPDATE sources SET last_fetched_at = ?2, last_error = NULL,
                        retry_after_until = NULL, consecutive_failures = 0,
                        etag = ?3, last_modified = ?4
                     WHERE id = ?1",
                )?
                .execute(params![source_id, at, etag, last_modified])?,
            None => self
                .conn
                .prepare_cached(
                    "UPDATE sources SET last_fetched_at = ?2, last_error = NULL,
                        retry_after_until = NULL, consecutive_failures = 0
                     WHERE id = ?1",
                )?
                .execute(params![source_id, at])?,
        };
        Ok(())
    }

    /// Note l'empreinte du contenu reçu ; `None` quand il n'a pas été
    /// entièrement enregistré et doit être relu au prochain passage.
    pub fn record_body_hash(&self, source_id: i64, hash: Option<&str>) -> DbResult<()> {
        self.conn
            .prepare_cached("UPDATE sources SET body_hash = ?2 WHERE id = ?1")?
            .execute(params![source_id, hash])?;
        Ok(())
    }

    /// Pour chaque article reçu, `true` s'il n'a pas à être écrit : déjà connu,
    /// supprimé auparavant ou sans identité. Seuls les autres ont besoin de leur
    /// texte de recherche (TAY-57).
    pub fn known_articles(&self, source_id: i64, articles: &[NewArticle]) -> DbResult<Vec<bool>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM articles WHERE source_id = ?1 AND dedup_key = ?2)
                 OR EXISTS (SELECT 1 FROM purged_articles WHERE source_id = ?1 AND dedup_key = ?2)",
        )?;
        articles
            .iter()
            .map(|article| match super::articles::dedup_key(article) {
                Some(key) => Ok(stmt.query_row(params![source_id, key], |row| row.get(0))?),
                None => Ok(true),
            })
            .collect()
    }

    /// Passage en échec : l'erreur est gardée pour l'affichage ;
    /// `retry_after_until` quand le site a demandé d'attendre.
    pub fn record_fetch_failure(
        &self,
        source_id: i64,
        at: i64,
        error: &str,
        retry_after_until: Option<i64>,
    ) -> DbResult<()> {
        self.conn
            .prepare_cached(
                "UPDATE sources SET last_fetched_at = ?2, last_error = ?3,
                    retry_after_until = ?4, consecutive_failures = consecutive_failures + 1
                 WHERE id = ?1",
            )?
            .execute(params![source_id, at, error, retry_after_until])?;
        Ok(())
    }

    /// Renomme une source ; `false` si elle n'existe pas.
    pub fn rename_source(&self, source_id: i64, title: &str) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("UPDATE sources SET title = ?2 WHERE id = ?1")?
            .execute(params![source_id, title])?;
        Ok(n > 0)
    }

    /// Supprime une source et, en cascade, tous ses articles.
    pub fn delete_source(&self, source_id: i64) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("DELETE FROM sources WHERE id = ?1")?
            .execute(params![source_id])?;
        Ok(n > 0)
    }
}
