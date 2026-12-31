//! Lectures et écritures pour l'import, l'export et la sauvegarde.

use rusqlite::{OptionalExtension, Row, params};

use super::articles::dedup_key;
use super::{Database, DbResult, NewArticle};

/// Article dont l'état compte pour une sauvegarde (lu ou gardé).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedArticle {
    pub id: i64,
    pub feed_url: String,
    pub guid: Option<String>,
    pub url: Option<String>,
    pub title: String,
    pub summary: Option<String>,
    pub published_at: Option<i64>,
    pub received_at: i64,
    pub is_read: bool,
    pub is_kept: bool,
}

pub(super) const SAVED_ARTICLES: &str =
    "SELECT s.feed_url, a.guid, a.url, a.title, a.summary, a.published_at,
            a.received_at, a.is_read, a.is_kept, a.id
     FROM articles a JOIN sources s ON s.id = a.source_id";

pub(super) fn saved_from_row(row: &Row<'_>) -> rusqlite::Result<SavedArticle> {
    Ok(SavedArticle {
        feed_url: row.get(0)?,
        guid: row.get(1)?,
        url: row.get(2)?,
        title: row.get(3)?,
        summary: row.get(4)?,
        published_at: row.get(5)?,
        received_at: row.get(6)?,
        is_read: row.get(7)?,
        is_kept: row.get(8)?,
        id: row.get(9)?,
    })
}

impl Database {
    pub fn source_id_by_feed_url(&self, feed_url: &str) -> DbResult<Option<i64>> {
        Ok(self
            .conn
            .prepare_cached("SELECT id FROM sources WHERE feed_url = ?1")?
            .query_row(params![feed_url], |row| row.get(0))
            .optional()?)
    }

    /// Catégorie de ce nom (sans tenir compte de la casse), créée au besoin.
    /// Renvoie son identifiant et si elle vient d'être créée.
    pub fn find_or_create_category(
        &self,
        name: &str,
        color: Option<&str>,
    ) -> DbResult<(i64, bool)> {
        let existing: Option<i64> = self
            .conn
            .prepare_cached("SELECT id FROM categories WHERE name = ?1 COLLATE NOCASE")?
            .query_row(params![name], |row| row.get(0))
            .optional()?;
        match existing {
            Some(id) => Ok((id, false)),
            None => Ok((self.insert_category(name, color)?, true)),
        }
    }

    /// Articles lus ou gardés, avec l'adresse du flux de leur source.
    pub fn saved_articles(&self) -> DbResult<Vec<SavedArticle>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "{SAVED_ARTICLES} WHERE a.is_read = 1 OR a.is_kept = 1 ORDER BY a.id"
        ))?;
        let rows = stmt.query_map([], saved_from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Restaure un article sauvegardé : ajouté s'il manque, puis son état lu /
    /// gardé appliqué (un état déjà « lu » ou « gardé » n'est jamais retiré).
    /// `false` si l'article n'a ni identifiant ni adresse.
    pub fn restore_article(
        &mut self,
        source_id: i64,
        article: &NewArticle,
        received_at: i64,
        read: bool,
        kept: bool,
    ) -> DbResult<bool> {
        let Some(key) = dedup_key(article) else {
            return Ok(false);
        };
        self.insert_articles(source_id, std::slice::from_ref(article), received_at)?;
        self.conn
            .prepare_cached(
                "UPDATE articles SET is_read = max(is_read, ?3), is_kept = max(is_kept, ?4)
                 WHERE source_id = ?1 AND dedup_key = ?2",
            )?
            .execute(params![source_id, key, read, kept])?;
        Ok(true)
    }
}
