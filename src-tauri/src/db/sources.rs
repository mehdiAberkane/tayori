use rusqlite::{OptionalExtension, Row, params};
use serde::Serialize;

use super::{Database, DbError, DbResult};

/// Source à enregistrer. Les adresses sont supposées déjà validées
/// (http(s), pas d'adresse interne) par l'appelant.
#[derive(Debug, Clone)]
pub struct NewSource {
    pub feed_url: String,
    pub site_url: Option<String>,
    pub title: String,
    pub category_id: Option<i64>,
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
}

const SOURCE_COLUMNS: &str =
    "id, feed_url, site_url, title, category_id, last_fetched_at, last_error, created_at";

fn source_from_row(row: &Row<'_>) -> rusqlite::Result<Source> {
    Ok(Source {
        id: row.get(0)?,
        feed_url: row.get(1)?,
        site_url: row.get(2)?,
        title: row.get(3)?,
        category_id: row.get(4)?,
        last_fetched_at: row.get(5)?,
        last_error: row.get(6)?,
        created_at: row.get(7)?,
    })
}

impl Database {
    /// Enregistre une source et renvoie son identifiant.
    /// Échoue si une source a déjà la même adresse de flux.
    pub fn insert_source(&self, source: &NewSource, now: i64) -> DbResult<i64> {
        self.conn
            .prepare_cached(
                "INSERT INTO sources (feed_url, site_url, title, category_id, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?
            .execute(params![
                source.feed_url,
                source.site_url,
                source.title,
                source.category_id,
                now
            ])
            .map_err(|e| match &e {
                // Seule l'unicité de feed_url : une catégorie inconnue (clé
                // étrangère) reste une erreur SQLite ordinaire.
                rusqlite::Error::SqliteFailure(err, _)
                    if err.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE =>
                {
                    DbError::SourceAlreadyExists
                }
                _ => e.into(),
            })?;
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
