//! Lu, gardé (TAY-80) et suivi des avis (TAY-81), partagés entre ordinateurs : une marque par état et par
//! article, même s'il n'est pas encore arrivé ici ou n'y est plus.
//!
//! Des déclencheurs notent dans `sync_touched` ce qui change ici, seulement
//! quand la synchronisation est active : aucune commande n'a à y penser.

use std::collections::HashMap;

use rusqlite::{OptionalExtension, Row, params};

use super::transfer::{SAVED_ARTICLES, saved_from_row};
use super::{Database, DbResult, Highlight, SavedArticle, Triage};
use crate::fingerprint::fnv1a;

/// État d'un article qu'une marque porte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MarkKind {
    Read,
    Kept,
    Triage,
}

impl MarkKind {
    pub const ALL: [Self; 3] = [Self::Read, Self::Kept, Self::Triage];

    pub fn code(self) -> u8 {
        match self {
            Self::Read => 0,
            Self::Kept => 1,
            Self::Triage => 2,
        }
    }

    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.code() == code)
    }

    /// Plus grande valeur possible ; 0 : non lu, non gardé, à traiter.
    pub fn max(self) -> u8 {
        if self == Self::Triage { 2 } else { 1 }
    }
}

fn kind_at(row: &Row<'_>, index: usize) -> rusqlite::Result<MarkKind> {
    // La contrainte CHECK de la table n'accepte que des codes connus.
    Ok(MarkKind::from_code(row.get(index)?).unwrap_or(MarkKind::Read))
}

const TRIAGES: [Triage; 2] = [Triage::Fixed, Triage::NotAffected];

fn triage_code(triage: Option<&str>) -> u8 {
    match triage.and_then(Triage::parse) {
        None => 0,
        Some(Triage::Fixed) => 1,
        Some(Triage::NotAffected) => 2,
    }
}

/// (empreinte de l'article, état)
pub type MarkId = (String, MarkKind);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkValue {
    pub value: u8,
    /// Millisecondes, et l'ordinateur qui a fait le changement.
    pub clock: i64,
    pub device: String,
}

/// Changement fait ici depuis le dernier passage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Touched {
    pub source_id: i64,
    pub id: MarkId,
    pub value: u8,
    pub at: i64,
}

/// Article de la base, avec ce que les marques en disent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkedArticle {
    pub id: i64,
    pub key: String,
    pub is_read: bool,
    pub is_kept: bool,
    pub triage: u8,
    pub received_at: i64,
}

impl MarkedArticle {
    pub fn value(&self, kind: MarkKind) -> u8 {
        match kind {
            MarkKind::Read => u8::from(self.is_read),
            MarkKind::Kept => u8::from(self.is_kept),
            MarkKind::Triage => self.triage,
        }
    }
}

/// Article gardé ou surligné, et la taille de son contenu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedArticle {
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
            .prepare_cached("SELECT source_id, dedup_key, state, value, at FROM sync_touched")?;
        let rows = stmt.query_map([], |r| {
            let kind = kind_at(r, 2)?;
            Ok(Touched {
                source_id: r.get(0)?,
                id: (mark_key(&r.get::<_, String>(1)?), kind),
                value: r.get(3)?,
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
            "SELECT key, state, value, clock, device FROM sync_marks WHERE source_id = ?1",
        )?;
        let rows = stmt.query_map([source_id], |r| {
            let mark = MarkValue {
                value: r.get(2)?,
                clock: r.get(3)?,
                device: r.get(4)?,
            };
            Ok(((r.get(0)?, kind_at(r, 1)?), mark))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Toutes les marques, avec l'adresse de leur source, dans un ordre stable.
    pub fn sync_marks(&self) -> DbResult<Vec<(String, MarkId, MarkValue)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT s.feed_url, m.key, m.state, m.value, m.clock, m.device
             FROM sync_marks m JOIN sources s ON s.id = m.source_id
             ORDER BY s.feed_url, m.key, m.state",
        )?;
        let rows = stmt.query_map([], |r| {
            let kind = kind_at(r, 2)?;
            let value = MarkValue {
                value: r.get(3)?,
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
                "INSERT OR REPLACE INTO sync_marks (source_id, key, state, value, clock, device)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?
            .execute(params![
                source_id,
                id.0,
                id.1.code(),
                mark.value,
                mark.clock,
                mark.device
            ])?;
        Ok(())
    }

    /// Oublie les lectures d'avant `read_before` (millisecondes), puis tout ce qui
    /// dépasse `max` marques : les articles gardés et les avis suivis restent en
    /// premier, puis les changements les plus récents.
    pub fn trim_sync_marks(&self, read_before: i64, max: usize) -> DbResult<()> {
        self.conn
            .prepare_cached("DELETE FROM sync_marks WHERE state = 0 AND clock < ?1")?
            .execute([read_before])?;
        let max = i64::try_from(max).unwrap_or(i64::MAX);
        let count: i64 = self
            .conn
            .prepare_cached("SELECT count(*) FROM sync_marks")?
            .query_row([], |r| r.get(0))?;
        if count > max {
            self.conn
                .prepare_cached(
                    "DELETE FROM sync_marks WHERE (source_id, key, state) IN (
                        SELECT source_id, key, state FROM sync_marks
                        ORDER BY (state > 0 AND value > 0) DESC, clock DESC, key
                        LIMIT -1 OFFSET ?1)",
                )?
                .execute([max])?;
        }
        Ok(())
    }

    /// Articles d'une source arrivés après `after_id`.
    pub fn marked_articles(&self, source_id: i64, after_id: i64) -> DbResult<Vec<MarkedArticle>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, dedup_key, is_read, is_kept, received_at, triage FROM articles
             WHERE source_id = ?1 AND id > ?2",
        )?;
        let rows = stmt.query_map([source_id, after_id], |r| {
            Ok(MarkedArticle {
                id: r.get(0)?,
                key: mark_key(&r.get::<_, String>(1)?),
                is_read: r.get(2)?,
                is_kept: r.get(3)?,
                received_at: r.get(4)?,
                triage: triage_code(r.get_ref(5)?.as_str_or_null()?),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Applique à un article l'état venu d'ailleurs. `read_at` ne bouge pas à la
    /// lecture : il ne compte que les lectures faites ici.
    pub fn set_marked(&self, article_id: i64, kind: MarkKind, value: u8) -> DbResult<()> {
        let sql = match (kind, value) {
            (MarkKind::Read, 0) => "UPDATE articles SET is_read = 0, read_at = NULL WHERE id = ?1",
            (MarkKind::Read, _) => "UPDATE articles SET is_read = 1 WHERE id = ?1",
            (MarkKind::Kept, 0) => "UPDATE articles SET is_kept = 0 WHERE id = ?1",
            (MarkKind::Kept, _) => "UPDATE articles SET is_kept = 1 WHERE id = ?1",
            (MarkKind::Triage, _) => {
                let triage = usize::from(value)
                    .checked_sub(1)
                    .and_then(|i| TRIAGES.get(i).copied());
                self.set_triage(article_id, triage)?;
                return Ok(());
            }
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
            for kind in MarkKind::ALL {
                if let Some(mark) = marks.get(&(article.key.clone(), kind))
                    && mark.value != article.value(kind)
                {
                    self.set_marked(article.id, kind, mark.value)?;
                    changed += 1;
                }
            }
        }
        Ok(changed)
    }

    /// Articles gardés ou surlignés, les derniers classés d'abord.
    pub fn shared_articles(&self) -> DbResult<Vec<SharedArticle>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT a.id, a.source_id, a.dedup_key, coalesce(octet_length(c.content), 0)
             FROM articles a LEFT JOIN article_contents c ON c.article_id = a.id
             WHERE a.is_kept = 1 OR a.id IN (SELECT article_id FROM highlights)
             ORDER BY a.sort_at DESC, a.id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(SharedArticle {
                id: r.get(0)?,
                source_id: r.get(1)?,
                key: mark_key(&r.get::<_, String>(2)?),
                content_bytes: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Un article, tel qu'une sauvegarde le décrit.
    pub fn saved_article(&self, id: i64) -> DbResult<Option<SavedArticle>> {
        Ok(self
            .conn
            .prepare_cached(&format!("{SAVED_ARTICLES} WHERE a.id = ?1"))?
            .query_row([id], saved_from_row)
            .optional()?)
    }

    /// Tous les surlignages : (source, empreinte de l'article, surlignage).
    pub fn sync_highlights(&self) -> DbResult<Vec<(i64, String, Highlight)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT a.source_id, a.dedup_key, h.id, h.article_id, h.quote, h.note, h.created_at
             FROM highlights h JOIN articles a ON a.id = h.article_id",
        )?;
        let rows = stmt.query_map([], |r| {
            let highlight = Highlight {
                id: r.get(2)?,
                article_id: r.get(3)?,
                quote: r.get(4)?,
                note: r.get(5)?,
                created_at: r.get(6)?,
            };
            Ok((r.get(0)?, mark_key(&r.get::<_, String>(1)?), highlight))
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
