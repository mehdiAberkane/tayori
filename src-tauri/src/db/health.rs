//! De quoi juger l'état d'une source : sa dernière publication et son rythme.

use rusqlite::params;

use super::{Database, DbResult};

/// Publications connues d'une source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Publications {
    pub source_id: i64,
    pub created_at: i64,
    /// Article le plus récent jamais reçu, même s'il a été nettoyé depuis.
    pub last_article_at: Option<i64>,
    /// Article le plus ancien encore dans la base.
    pub oldest_at: Option<i64>,
    /// Articles datés d'après le début de la période demandée.
    pub recent: u32,
}

impl Database {
    /// Publications de toutes les sources, comptées depuis `since`.
    pub fn publications(&self, since: i64) -> DbResult<Vec<Publications>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, created_at, last_article_at,
                    (SELECT min(sort_at) FROM articles WHERE source_id = sources.id),
                    (SELECT count(*) FROM articles
                     WHERE source_id = sources.id AND sort_at >= ?1)
             FROM sources ORDER BY id",
        )?;
        let rows = stmt.query_map(params![since], |row| {
            Ok(Publications {
                source_id: row.get(0)?,
                created_at: row.get(1)?,
                last_article_at: row.get(2)?,
                oldest_at: row.get(3)?,
                recent: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Note l'adresse vers laquelle le site renvoie pour de bon, ou l'oublie.
    pub fn set_moved_to(&self, source_id: i64, to: Option<&str>) -> DbResult<()> {
        self.conn
            .prepare_cached(
                "UPDATE sources SET moved_to = ?2 WHERE id = ?1 AND moved_to IS NOT ?2",
            )?
            .execute(params![source_id, to])?;
        Ok(())
    }

    /// Remplace l'adresse d'une source. Ses articles restent ; ce que l'ancienne
    /// adresse avait laissé (validateurs, erreur, attente) est oublié.
    pub fn set_feed_url(&self, source_id: i64, feed_url: &str) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached(
                "UPDATE sources SET feed_url = ?2, moved_to = NULL, etag = NULL,
                        last_modified = NULL, retry_after_until = NULL,
                        last_error = NULL, consecutive_failures = 0
                 WHERE id = ?1",
            )?
            .execute(params![source_id, feed_url])
            .map_err(super::sources::already_exists)?;
        Ok(n > 0)
    }
}
