//! Bornes de la base : plafonds par source, nettoyage des vieux articles et
//! place rendue au disque. Un article gardé « à lire plus tard » n'est jamais
//! supprimé, et ne compte pas dans le plafond.
//!
//! La clé d'un article supprimé est gardée dans `purged_articles`, pour qu'il ne
//! revienne pas comme nouveau s'il est encore dans le flux.

use rusqlite::{Connection, params};

use super::{Database, DbResult};

/// Articles gardés par source, les plus récents d'abord.
pub const MAX_ARTICLES_PER_SOURCE: u32 = 2_000;
/// Traces d'articles supprimés gardées par source, les plus récentes d'abord.
pub const MAX_PURGED_PER_SOURCE: u32 = 5_000;

/// Dates limites d'un nettoyage (secondes Unix) ; `None` : pas de limite d'âge.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PurgeLimits {
    /// Les articles lus reçus avant cette date sont supprimés.
    pub read_before: Option<i64>,
    /// Les articles non lus reçus avant cette date sont supprimés.
    pub unread_before: Option<i64>,
    /// Les traces d'articles supprimés avant cette date sont oubliées.
    pub forget_before: i64,
}

/// Supprime les articles d'une source au-delà du plafond et ses traces en trop.
/// Une source sous ses plafonds est sautée après deux comptes faits sur les
/// seuls index : sans eux, chaque nettoyage relisait 2 000 lignes par source,
/// deux fois (TAY-61).
fn trim(conn: &Connection, source_id: i64, now: i64) -> DbResult<u64> {
    let count = |sql: &str| -> DbResult<i64> {
        Ok(conn
            .prepare_cached(sql)?
            .query_row([source_id], |row| row.get(0))?)
    };
    let mut deleted = 0;
    // Les articles gardés y comptent : la source n'est sautée que si elle est
    // sûrement sous le plafond.
    if count("SELECT count(*) FROM articles WHERE source_id = ?1")?
        > i64::from(MAX_ARTICLES_PER_SOURCE)
    {
        deleted = trim_articles(conn, source_id, now)?;
    }
    if count("SELECT count(*) FROM purged_articles WHERE source_id = ?1")?
        > i64::from(MAX_PURGED_PER_SOURCE)
    {
        conn.prepare_cached(
            "DELETE FROM purged_articles WHERE source_id = ?1 AND dedup_key IN (
                 SELECT dedup_key FROM purged_articles WHERE source_id = ?1
                 ORDER BY purged_at DESC, dedup_key LIMIT -1 OFFSET ?2
             )",
        )?
        .execute(params![source_id, MAX_PURGED_PER_SOURCE])?;
    }
    Ok(deleted)
}

/// Supprime les articles d'une source au-delà du plafond, en gardant leur trace.
fn trim_articles(conn: &Connection, source_id: i64, now: i64) -> DbResult<u64> {
    const EXTRA: &str = "SELECT id FROM articles WHERE source_id = ?1 AND is_kept = 0
                           AND id NOT IN (SELECT article_id FROM highlights)
                         ORDER BY sort_at DESC, id DESC LIMIT -1 OFFSET ?2";
    conn.prepare_cached(&format!(
        "INSERT OR IGNORE INTO purged_articles (source_id, dedup_key, purged_at)
         SELECT source_id, dedup_key, ?3 FROM articles WHERE id IN ({EXTRA})"
    ))?
    .execute(params![source_id, MAX_ARTICLES_PER_SOURCE, now])?;
    let deleted = conn
        .prepare_cached(&format!("DELETE FROM articles WHERE id IN ({EXTRA})"))?
        .execute(params![source_id, MAX_ARTICLES_PER_SOURCE])?;
    Ok(deleted as u64)
}

impl Database {
    /// Ramène une source à son plafond d'articles.
    pub fn trim_source(&mut self, source_id: i64, now: i64) -> DbResult<u64> {
        let tx = self.conn.transaction()?;
        let deleted = trim(&tx, source_id, now)?;
        tx.commit()?;
        Ok(deleted)
    }

    /// Supprime les articles trop vieux, puis ceux au-delà du plafond de chaque
    /// source, et oublie les vieilles traces.
    pub fn purge_articles(&mut self, limits: &PurgeLimits, now: i64) -> DbResult<u64> {
        let tx = self.conn.transaction()?;
        let mut deleted = 0;
        for (is_read, before) in [(true, limits.read_before), (false, limits.unread_before)] {
            let Some(before) = before else { continue };
            tx.prepare_cached(
                "INSERT OR IGNORE INTO purged_articles (source_id, dedup_key, purged_at)
                 SELECT source_id, dedup_key, ?3 FROM articles
                 WHERE is_kept = 0 AND is_read = ?1 AND received_at < ?2
                   AND id NOT IN (SELECT article_id FROM highlights)",
            )?
            .execute(params![is_read, before, now])?;
            deleted += tx
                .prepare_cached(
                    "DELETE FROM articles
                     WHERE is_kept = 0 AND is_read = ?1 AND received_at < ?2
                       AND id NOT IN (SELECT article_id FROM highlights)",
                )?
                .execute(params![is_read, before])? as u64;
        }
        tx.prepare_cached("DELETE FROM purged_articles WHERE purged_at < ?1")?
            .execute(params![limits.forget_before])?;
        let sources = tx
            .prepare_cached("SELECT id FROM sources")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<Vec<i64>, _>>()?;
        for id in sources {
            deleted += trim(&tx, id, now)?;
        }
        tx.commit()?;
        Ok(deleted)
    }

    /// Prépare la base à rendre sa place libre au disque. Une base d'avant ce
    /// réglage est réécrite une seule fois.
    pub(super) fn enable_incremental_vacuum(conn: &Connection) -> DbResult<()> {
        const INCREMENTAL: i64 = 2;
        let mode: i64 = conn.pragma_query_value(None, "auto_vacuum", |row| row.get(0))?;
        if mode != INCREMENTAL {
            conn.execute_batch("PRAGMA auto_vacuum = INCREMENTAL; VACUUM;")?;
        }
        Ok(())
    }

    /// Rend au disque la place libérée et met à jour les statistiques de SQLite.
    pub fn compact(&self) -> DbResult<()> {
        self.conn.execute_batch("PRAGMA optimize;")?;
        let free: i64 = self
            .conn
            .pragma_query_value(None, "freelist_count", |row| row.get(0))?;
        if free > 0 {
            // Une page est rendue à chaque pas : `execute_batch` s'arrêterait à la première.
            let mut stmt = self.conn.prepare("PRAGMA incremental_vacuum")?;
            let mut rows = stmt.query([])?;
            while rows.next()?.is_some() {}
            drop(rows);
            self.conn
                .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        }
        Ok(())
    }

    /// Taille de la base, en octets.
    pub fn size_bytes(&self) -> DbResult<u64> {
        let pragma = |name: &str| -> DbResult<u64> {
            let value: i64 = self.conn.pragma_query_value(None, name, |row| row.get(0))?;
            Ok(u64::try_from(value).unwrap_or(0))
        };
        Ok(pragma("page_count")?.saturating_mul(pragma("page_size")?))
    }
}
