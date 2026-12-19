//! Compteurs de non-lus : par source pour la barre latérale, total seul pour
//! l'info-bulle de la zone de notification.

use super::{Database, DbResult, UnreadCount, UnreadCounts};

impl Database {
    /// Non lus, au total et par source (les sources sans non lu sont omises).
    pub fn unread_counts(&self) -> DbResult<UnreadCounts> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT source_id, COUNT(*) FROM articles WHERE is_read = 0
             GROUP BY source_id ORDER BY source_id",
        )?;
        let by_source = stmt
            .query_map([], |row| {
                let count: i64 = row.get(1)?;
                Ok(UnreadCount {
                    source_id: row.get(0)?,
                    count: count.unsigned_abs(),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let kept: i64 = self
            .conn
            .prepare_cached("SELECT COUNT(*) FROM articles WHERE is_kept = 1")?
            .query_row([], |row| row.get(0))?;
        let all: u64 = by_source.iter().map(|c| c.count).sum();
        Ok(UnreadCounts {
            total: all - self.unread_twins()?,
            by_source,
            kept: kept.unsigned_abs(),
        })
    }

    /// Nombre de non-lus, doublons comptés une fois : seul ce total sert à
    /// l'info-bulle, sans le détail par source.
    pub fn unread_total(&self) -> DbResult<u64> {
        let all: i64 = self
            .conn
            .prepare_cached("SELECT COUNT(*) FROM articles WHERE is_read = 0")?
            .query_row([], |row| row.get(0))?;
        Ok(all.unsigned_abs() - self.unread_twins()?)
    }

    /// Non-lus en trop dans les groupes de doublons (un par groupe reste).
    fn unread_twins(&self) -> DbResult<u64> {
        let twins: i64 = self
            .conn
            .prepare_cached(
                // Imposé : avec ses statistiques, SQLite préférait l'index des
                // groupes, qui oblige à lire chaque article.
                "SELECT COUNT(*) - COUNT(DISTINCT group_id)
                 FROM articles INDEXED BY idx_articles_unread_group
                 WHERE group_id IS NOT NULL AND is_read = 0",
            )?
            .query_row([], |row| row.get(0))?;
        Ok(twins.unsigned_abs())
    }
}
