//! Résumés du jour, un par catégorie, gardés `KEEP_DAYS` jours.

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use super::{AiProvider, Database, DbResult};

/// Jours gardés, celui d'aujourd'hui compris.
pub const KEEP_DAYS: u32 = 7;

/// Catégorie qui a des non lus récents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigestTopic {
    /// `None` : les sources sans catégorie.
    pub category_id: Option<i64>,
    pub category: Option<String>,
    pub unread: u32,
}

/// Article à résumer, tel qu'enregistré : rien n'y est encore nettoyé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigestArticle {
    pub source: String,
    pub title: String,
    pub summary: Option<String>,
    pub content: Option<String>,
}

/// Résumé d'une catégorie pour un jour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Digest {
    /// Jour local, `AAAA-MM-JJ`.
    pub day: String,
    pub category_id: Option<i64>,
    /// Nom au moment du résumé.
    pub category: Option<String>,
    pub written_at: i64,
    pub provider: AiProvider,
    /// Texte brut écrit par un modèle.
    pub text: String,
    /// Articles lus par le modèle, sur `unread` non lus récents.
    pub articles: u32,
    pub unread: u32,
}

impl Database {
    /// Catégories qui ont des non lus classés depuis `since`, par nom ; les sources
    /// sans catégorie en dernier.
    pub fn digest_topics(&self, since: i64, limit: u32) -> DbResult<Vec<DigestTopic>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT s.category_id, c.name, count(*)
             FROM articles a
             JOIN sources s ON s.id = a.source_id
             LEFT JOIN categories c ON c.id = s.category_id
             WHERE a.is_read = 0 AND a.sort_at >= ?1
             GROUP BY s.category_id
             ORDER BY c.name IS NULL, c.name COLLATE NOCASE, s.category_id
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![since, limit], |row| {
            Ok(DigestTopic {
                category_id: row.get(0)?,
                category: row.get(1)?,
                unread: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Les `limit` non lus les plus récents d'une catégorie que `wanted` (titre,
    /// résumé du flux) accepte. Les contenus au-delà ne sont pas lus.
    pub fn digest_articles(
        &self,
        category_id: Option<i64>,
        since: i64,
        limit: usize,
        wanted: impl Fn(&str, Option<&str>) -> bool,
    ) -> DbResult<Vec<DigestArticle>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT s.title, a.title, a.summary, ct.content, a.group_id
             FROM articles a
             JOIN sources s ON s.id = a.source_id
             LEFT JOIN article_contents ct ON ct.article_id = a.id
             WHERE a.is_read = 0 AND a.sort_at >= ?1 AND s.category_id IS ?2
               AND NOT EXISTS (
                 SELECT 1 FROM articles o JOIN sources os ON os.id = o.source_id
                 WHERE o.group_id = a.group_id AND o.id < a.id AND o.is_read = 0
                   AND o.sort_at >= ?1 AND os.category_id IS ?2)
             ORDER BY a.sort_at DESC, a.id DESC",
        )?;
        let mut rows = stmt.query(params![since, category_id])?;
        let mut found = Vec::new();
        // La même annonce n'est résumée qu'une fois, d'après le premier article
        // reçu (TAY-45), comme dans la liste.
        let mut groups = std::collections::HashSet::new();
        while found.len() < limit
            && let Some(row) = rows.next()?
        {
            let title: String = row.get(1)?;
            let summary: Option<String> = row.get(2)?;
            let group: Option<i64> = row.get(4)?;
            if wanted(&title, summary.as_deref()) && group.is_none_or(|g| groups.insert(g)) {
                found.push(DigestArticle {
                    source: row.get(0)?,
                    title,
                    summary,
                    content: row.get(3)?,
                });
            }
        }
        Ok(found)
    }

    /// Empreinte de la demande qui a écrit le résumé du jour d'une catégorie
    /// (TAY-58) : la même demande n'est pas refaite.
    pub fn digest_fingerprint(
        &self,
        category_id: Option<i64>,
        now: i64,
    ) -> DbResult<Option<String>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT fingerprint FROM digests
                 WHERE day = date(?1, 'unixepoch', 'localtime') AND category_id = ?2",
            )?
            .query_row(params![now, category_id.unwrap_or(0)], |row| row.get(0))
            .optional()?
            .flatten())
    }

    /// Enregistre le résumé d'une catégorie, à la place de celui du même jour,
    /// avec l'empreinte de la demande (`fingerprint`).
    pub fn save_digest(
        &self,
        topic: &DigestTopic,
        provider: AiProvider,
        written: (&str, &str),
        articles: u32,
        now: i64,
    ) -> DbResult<()> {
        let (text, fingerprint) = written;
        self.conn
            .prepare_cached(
                "INSERT OR REPLACE INTO digests
                    (day, category_id, category, written_at, provider, text, articles, unread,
                     fingerprint)
                 VALUES (date(?1, 'unixepoch', 'localtime'), ?2, ?3, ?1, ?4, ?5, ?6, ?7, ?8)",
            )?
            .execute(params![
                now,
                topic.category_id.unwrap_or(0),
                topic.category,
                provider.as_db(),
                text,
                articles,
                topic.unread,
                fingerprint
            ])?;
        self.purge_digests(now)
    }

    /// Oublie les résumés trop vieux.
    pub fn purge_digests(&self, now: i64) -> DbResult<()> {
        self.conn
            .prepare_cached(
                "DELETE FROM digests
                 WHERE day <= date(?1, 'unixepoch', 'localtime', '-' || ?2 || ' days')",
            )?
            .execute(params![now, KEEP_DAYS])?;
        Ok(())
    }

    /// Tous les résumés gardés : le jour le plus récent d'abord, puis par catégorie.
    pub fn list_digests(&self) -> DbResult<Vec<Digest>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT day, category_id, category, written_at, provider, text, articles, unread
             FROM digests
             ORDER BY day DESC, category IS NULL, category COLLATE NOCASE, category_id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Digest {
                day: row.get(0)?,
                category_id: Some(row.get(1)?).filter(|&id| id != 0),
                category: row.get(2)?,
                written_at: row.get(3)?,
                provider: AiProvider::from_db(Some(&row.get::<_, String>(4)?)),
                text: row.get(5)?,
                articles: row.get(6)?,
                unread: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}
