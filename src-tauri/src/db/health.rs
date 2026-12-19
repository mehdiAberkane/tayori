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
    /// Parmi eux, ceux qui ont été lus un par un (TAY-65).
    pub opened: u32,
}

/// Temps au bout duquel une redirection revue peut être proposée.
pub const MOVE_CONFIRM_SECS: i64 = 24 * 3600;

impl Database {
    /// Publications de toutes les sources, comptées depuis `since`.
    pub fn publications(&self, since: i64) -> DbResult<Vec<Publications>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, created_at, last_article_at,
                    (SELECT min(sort_at) FROM articles WHERE source_id = sources.id),
                    (SELECT count(*) FROM articles
                     WHERE source_id = sources.id AND sort_at >= ?1),
                    (SELECT count(*) FROM articles
                     WHERE source_id = sources.id AND sort_at >= ?1 AND read_at IS NOT NULL)
             FROM sources ORDER BY id",
        )?;
        let rows = stmt.query_map(params![since], |row| {
            Ok(Publications {
                source_id: row.get(0)?,
                created_at: row.get(1)?,
                last_article_at: row.get(2)?,
                oldest_at: row.get(3)?,
                recent: row.get(4)?,
                opened: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Date depuis laquelle les lectures sont notées (`read_at`) ; avant, un
    /// article lu ne dit pas s'il a été ouvert.
    pub fn read_stats_since(&self) -> DbResult<i64> {
        Ok(self
            .setting("read_stats_since")?
            .and_then(|v| v.parse().ok())
            .unwrap_or(0))
    }

    /// Note l'adresse vers laquelle le site renvoie pour de bon, ou l'oublie.
    /// Une redirection `trusted` (rien n'a pu l'injecter) peut être proposée tout
    /// de suite ; une autre seulement quand elle est revue au moins
    /// `MOVE_CONFIRM_SECS` après la première fois (TAY-47). Une redirection
    /// absente d'un passage, ou vers une autre adresse, repart de zéro.
    pub fn note_move(
        &self,
        source_id: i64,
        to: Option<&str>,
        trusted: bool,
        now: i64,
    ) -> DbResult<()> {
        // Les expressions lisent la ligne d'avant la mise à jour.
        self.conn
            .prepare_cached(
                "UPDATE sources SET
                    moved_seen_at = CASE
                        WHEN ?2 IS NULL OR ?3 THEN NULL
                        WHEN moved_to IS NOT ?2 THEN ?4
                        WHEN moved_seen_at IS NULL OR ?4 - moved_seen_at >= ?5 THEN NULL
                        ELSE moved_seen_at
                    END,
                    moved_to = ?2
                 WHERE id = ?1",
            )?
            .execute(params![source_id, to, trusted, now, MOVE_CONFIRM_SECS])?;
        Ok(())
    }

    /// Oublie l'attente demandée par les sources en HTTP : un `Retry-After` a
    /// pu y être injecté par le réseau. Pour une actualisation demandée à la
    /// main ; `None` : toutes les sources.
    pub fn forget_insecure_waits(&self, source_id: Option<i64>) -> DbResult<()> {
        self.conn
            .prepare_cached(
                "UPDATE sources SET retry_after_until = NULL
                 WHERE retry_after_until IS NOT NULL AND feed_url LIKE 'http://%'
                   AND (?1 IS NULL OR id = ?1)",
            )?
            .execute(params![source_id])?;
        Ok(())
    }

    /// Remplace l'adresse d'une source. Ses articles restent ; ce que l'ancienne
    /// adresse avait laissé (validateurs, erreur, attente) est oublié.
    pub fn set_feed_url(&self, source_id: i64, feed_url: &str) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached(
                "UPDATE sources SET feed_url = ?2, moved_to = NULL, moved_seen_at = NULL, etag = NULL,
                        last_modified = NULL, retry_after_until = NULL,
                        last_error = NULL, consecutive_failures = 0
                 WHERE id = ?1",
            )?
            .execute(params![source_id, feed_url])
            .map_err(super::sources::already_exists)?;
        Ok(n > 0)
    }
}
