//! Lu et gardé, partagés entre ordinateurs (TAY-80) : une marque par état et par
//! article, même s'il n'est pas encore arrivé ici ou n'y est plus.
//!
//! Des déclencheurs notent dans `sync_touched` ce qui change ici, seulement
//! quand la synchronisation est active : aucune commande n'a à y penser.

use std::collections::HashMap;

use rusqlite::params;

use super::{Database, DbResult};
use crate::fingerprint::fnv1a;

/// État d'un article qu'une marque porte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MarkKind {
    Read,
    Kept,
}

impl MarkKind {
    pub fn code(self) -> u8 {
        u8::from(self == Self::Kept)
    }

    pub fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Read),
            1 => Some(Self::Kept),
            _ => None,
        }
    }
}

/// (empreinte de l'article, état)
pub type MarkId = (String, MarkKind);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkValue {
    pub on: bool,
    /// Millisecondes, et l'ordinateur qui a fait le changement.
    pub clock: i64,
    pub device: String,
}

/// Changement fait ici depuis le dernier passage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Touched {
    pub source_id: i64,
    pub id: MarkId,
    pub on: bool,
    pub at: i64,
}

/// Article de la base, avec ce que les marques en disent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkedArticle {
    pub id: i64,
    pub key: String,
    pub is_read: bool,
    pub is_kept: bool,
    pub received_at: i64,
}

impl MarkedArticle {
    pub fn is(&self, kind: MarkKind) -> bool {
        match kind {
            MarkKind::Read => self.is_read,
            MarkKind::Kept => self.is_kept,
        }
    }
}

/// Article gardé et la taille de son contenu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptArticle {
    pub id: i64,
    pub source_id: i64,
    pub key: String,
    pub content_bytes: i64,
}

/// Empreinte d'un article dans sa source. Deux articles qui la partageraient
/// seraient de la même source : aucun autre site ne peut en profiter.
pub fn mark_key(dedup_key: &str) -> String {
    fnv1a([dedup_key.as_bytes()])
}

impl Database {
    pub fn sync_touched(&self) -> DbResult<Vec<Touched>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT source_id, dedup_key, kept, value, at FROM sync_touched")?;
        let rows = stmt.query_map([], |r| {
            let kind = if r.get(2)? {
                MarkKind::Kept
            } else {
                MarkKind::Read
            };
            Ok(Touched {
                source_id: r.get(0)?,
                id: (mark_key(&r.get::<_, String>(1)?), kind),
                on: r.get(3)?,
                at: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn clear_sync_touched(&self) -> DbResult<()> {
        self.conn.execute("DELETE FROM sync_touched", [])?;
        Ok(())
    }

    pub fn sync_marks_of(&self, source_id: i64) -> DbResult<HashMap<MarkId, MarkValue>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT key, kept, value, clock, device FROM sync_marks WHERE source_id = ?1",
        )?;
        let rows = stmt.query_map([source_id], |r| {
            let (kept, value) = (r.get(1)?, (r.get(2)?, r.get(3)?, r.get(4)?));
            let kind = if kept { MarkKind::Kept } else { MarkKind::Read };
            let (on, clock, device) = value;
            Ok(((r.get(0)?, kind), MarkValue { on, clock, device }))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Toutes les marques, avec l'adresse de leur source, dans un ordre stable.
    pub fn sync_marks(&self) -> DbResult<Vec<(String, MarkId, MarkValue)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT s.feed_url, m.key, m.kept, m.value, m.clock, m.device
             FROM sync_marks m JOIN sources s ON s.id = m.source_id
             ORDER BY s.feed_url, m.key, m.kept",
        )?;
        let rows = stmt.query_map([], |r| {
            let kind = if r.get(2)? {
                MarkKind::Kept
            } else {
                MarkKind::Read
            };
            let value = MarkValue {
                on: r.get(3)?,
                clock: r.get(4)?,
                device: r.get(5)?,
            };
            Ok((r.get(0)?, (r.get(1)?, kind), value))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn save_sync_mark(&self, source_id: i64, id: &MarkId, mark: &MarkValue) -> DbResult<()> {
        self.conn
            .prepare_cached(
                "INSERT OR REPLACE INTO sync_marks (source_id, key, kept, value, clock, device)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?
            .execute(params![
                source_id,
                id.0,
                id.1 == MarkKind::Kept,
                mark.on,
                mark.clock,
                mark.device
            ])?;
        Ok(())
    }

    /// Oublie les lectures d'avant `read_before` (millisecondes), puis tout ce qui
    /// dépasse `max` marques : les articles gardés restent en premier, puis les
    /// changements les plus récents.
    pub fn trim_sync_marks(&self, read_before: i64, max: usize) -> DbResult<()> {
        self.conn
            .prepare_cached("DELETE FROM sync_marks WHERE kept = 0 AND clock < ?1")?
            .execute([read_before])?;
        let max = i64::try_from(max).unwrap_or(i64::MAX);
        let count: i64 = self
            .conn
            .prepare_cached("SELECT count(*) FROM sync_marks")?
            .query_row([], |r| r.get(0))?;
        if count > max {
            self.conn
                .prepare_cached(
                    "DELETE FROM sync_marks WHERE (source_id, key, kept) IN (
                        SELECT source_id, key, kept FROM sync_marks
                        ORDER BY (kept = 1 AND value = 1) DESC, clock DESC, key
                        LIMIT -1 OFFSET ?1)",
                )?
                .execute([max])?;
        }
        Ok(())
    }

    /// Articles d'une source arrivés après `after_id`.
    pub fn marked_articles(&self, source_id: i64, after_id: i64) -> DbResult<Vec<MarkedArticle>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, dedup_key, is_read, is_kept, received_at FROM articles
             WHERE source_id = ?1 AND id > ?2",
        )?;
        let rows = stmt.query_map([source_id, after_id], |r| {
            Ok(MarkedArticle {
                id: r.get(0)?,
                key: mark_key(&r.get::<_, String>(1)?),
                is_read: r.get(2)?,
                is_kept: r.get(3)?,
                received_at: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Applique à un article l'état venu d'ailleurs. `read_at` ne bouge pas à la
    /// lecture : il ne compte que les lectures faites ici.
    pub fn set_marked(&self, article_id: i64, kind: MarkKind, on: bool) -> DbResult<()> {
        let sql = match (kind, on) {
            (MarkKind::Read, true) => "UPDATE articles SET is_read = 1 WHERE id = ?1",
            (MarkKind::Read, false) => {
                "UPDATE articles SET is_read = 0, read_at = NULL WHERE id = ?1"
            }
            (MarkKind::Kept, true) => "UPDATE articles SET is_kept = 1 WHERE id = ?1",
            (MarkKind::Kept, false) => "UPDATE articles SET is_kept = 0 WHERE id = ?1",
        };
        self.conn.prepare_cached(sql)?.execute([article_id])?;
        Ok(())
    }

    /// Donne aux articles arrivés après `after_id` l'état déjà choisi sur un autre
    /// ordinateur. À appeler après les règles de tri, qui ne le défont pas, et
    /// avant la notification, qui n'annonce pas un article lu.
    pub fn apply_sync_marks(&self, source_id: i64, after_id: i64) -> DbResult<usize> {
        let marks = self.sync_marks_of(source_id)?;
        if marks.is_empty() {
            return Ok(0);
        }
        let mut changed = 0;
        for article in self.marked_articles(source_id, after_id)? {
            for kind in [MarkKind::Read, MarkKind::Kept] {
                if let Some(mark) = marks.get(&(article.key.clone(), kind))
                    && mark.on != article.is(kind)
                {
                    self.set_marked(article.id, kind, mark.on)?;
                    changed += 1;
                }
            }
        }
        Ok(changed)
    }

    /// Articles gardés, les derniers classés d'abord.
    pub fn kept_articles(&self) -> DbResult<Vec<KeptArticle>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT a.id, a.source_id, a.dedup_key, coalesce(octet_length(c.content), 0)
             FROM articles a LEFT JOIN article_contents c ON c.article_id = a.id
             WHERE a.is_kept = 1 ORDER BY a.sort_at DESC, a.id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(KeptArticle {
                id: r.get(0)?,
                source_id: r.get(1)?,
                key: mark_key(&r.get::<_, String>(2)?),
                content_bytes: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Oublie qu'un article a été supprimé ici, pour qu'il puisse revenir.
    pub fn forget_purged(&self, source_id: i64, dedup_key: &str) -> DbResult<()> {
        self.conn
            .prepare_cached("DELETE FROM purged_articles WHERE source_id = ?1 AND dedup_key = ?2")?
            .execute(params![source_id, dedup_key])?;
        Ok(())
    }
}
