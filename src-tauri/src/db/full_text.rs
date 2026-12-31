//! Article entier chargé depuis sa page, à la place de l'extrait du flux.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use url::Url;

use super::{Database, DbResult, NewArticle};
use crate::kinds::youtube;

/// Ce que le lecteur peut faire pour afficher l'article en entier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FullText {
    /// Pas d'adresse, avis d'une base de vulnérabilités, ou vidéo YouTube.
    Unavailable,
    /// À la demande.
    Available,
    /// La source est réglée pour charger l'article dès l'ouverture.
    Automatic,
    Loaded,
}

/// Vrai si l'adresse enregistrée d'un article mène à une vidéo YouTube.
pub fn is_video(url: Option<&str>) -> bool {
    url.and_then(|u| Url::parse(u).ok())
        .is_some_and(|u| youtube::is_video(&u))
}

/// Donne à un article connu mais sans contenu celui que le flux apporte
/// maintenant (TAY-77). Un contenu déjà là n'est jamais réécrit.
pub(super) fn fill_missing(
    conn: &Connection,
    source_id: i64,
    key: &str,
    article: &NewArticle,
) -> DbResult<()> {
    let Some(content) = &article.content else {
        return Ok(());
    };
    let empty: Option<i64> = conn
        .prepare_cached(
            "SELECT id FROM articles WHERE source_id = ?1 AND dedup_key = ?2
                AND NOT EXISTS (SELECT 1 FROM article_contents WHERE article_id = articles.id)",
        )?
        .query_row(params![source_id, key], |r| r.get(0))
        .optional()?;
    let Some(id) = empty else {
        return Ok(());
    };
    conn.prepare_cached("UPDATE articles SET summary = coalesce(summary, ?2) WHERE id = ?1")?
        .execute(params![id, article.summary])?;
    write_content(conn, id, content, &super::articles::index_text(article))
}

/// Écrit le contenu d'un article et son texte de recherche.
fn write_content(conn: &Connection, id: i64, content: &str, index_text: &str) -> DbResult<()> {
    conn.prepare_cached(
        "INSERT OR REPLACE INTO article_contents (article_id, content) VALUES (?1, ?2)",
    )?
    .execute(params![id, content])?;
    conn.prepare_cached("DELETE FROM articles_fts WHERE rowid = ?1")?
        .execute([id])?;
    conn.prepare_cached(
        "INSERT INTO articles_fts (rowid, title, summary, body)
         SELECT id, title, coalesce(summary, ''), ?2 FROM articles WHERE id = ?1",
    )?
    .execute(params![id, index_text])?;
    Ok(())
}

impl Database {
    pub fn full_text(&self, article_id: i64) -> DbResult<FullText> {
        let found = self
            .conn
            .prepare_cached(
                "SELECT a.is_full, s.load_full, a.url IS NULL OR s.is_vuln, a.url
                 FROM articles a JOIN sources s ON s.id = a.source_id WHERE a.id = ?1",
            )?
            .query_row([article_id], |r| {
                let url: Option<String> = r.get(3)?;
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, is_video(url.as_deref())))
            })
            .optional()?
            // La page d'une vidéo ne donne que les menus de YouTube.
            .filter(|(.., video)| !video)
            .map(|(full, automatic, no_page, _)| (full, automatic, no_page));
        Ok(match found {
            None | Some((false, _, true)) => FullText::Unavailable,
            Some((true, _, _)) => FullText::Loaded,
            Some((_, true, _)) => FullText::Automatic,
            Some(_) => FullText::Available,
        })
    }

    /// Remplace l'extrait par l'article entier. Le flux ne réécrit jamais un
    /// article connu : il reste. `index_text` : son texte brut, pour la recherche.
    pub fn save_full_text(
        &mut self,
        article_id: i64,
        content: &str,
        index_text: &str,
    ) -> DbResult<bool> {
        let tx = self.conn.savepoint()?;
        let n = tx
            .prepare_cached("UPDATE articles SET is_full = 1 WHERE id = ?1")?
            .execute(params![article_id])?;
        if n > 0 {
            write_content(&tx, article_id, content, index_text)?;
        }
        tx.commit()?;
        Ok(n > 0)
    }

    /// Charge en entier, dès l'ouverture, les articles de la source.
    pub fn set_source_load_full(&self, id: i64, load: bool) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("UPDATE sources SET load_full = ?2 WHERE id = ?1")?
            .execute(params![id, load])?;
        Ok(n > 0)
    }
}
