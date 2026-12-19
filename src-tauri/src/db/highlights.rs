//! Passages surlignés dans le lecteur, avec une note facultative (TAY-69).
//! Ils ne viennent pas d'un flux : seul l'utilisateur en crée, dans les bornes
//! ci-dessous.

use rusqlite::{Row, params};
use serde::Serialize;

use super::{Database, DbResult};

/// Surlignages d'un même article.
pub const MAX_HIGHLIGHTS_PER_ARTICLE: u32 = 100;
/// Surlignages en tout.
pub const MAX_HIGHLIGHTS: u32 = 5000;
/// Longueur d'un passage ou d'une note, en caractères.
pub const MAX_HIGHLIGHT_CHARS: usize = 2000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Highlight {
    pub id: i64,
    pub article_id: i64,
    pub quote: String,
    pub note: String,
    pub created_at: i64,
}

/// Un surlignage et l'article d'où il vient, pour la page « Surlignages ».
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightEntry {
    #[serde(flatten)]
    pub highlight: Highlight,
    pub article_title: String,
    pub article_url: Option<String>,
    pub source_id: i64,
}

const COLUMNS: &str = "h.id, h.article_id, h.quote, h.note, h.created_at";

fn highlight_from_row(row: &Row<'_>) -> rusqlite::Result<Highlight> {
    Ok(Highlight {
        id: row.get(0)?,
        article_id: row.get(1)?,
        quote: row.get(2)?,
        note: row.get(3)?,
        created_at: row.get(4)?,
    })
}

impl Database {
    /// Surlignages d'un article, dans l'ordre où ils ont été faits.
    pub fn article_highlights(&self, article_id: i64) -> DbResult<Vec<Highlight>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM highlights h WHERE h.article_id = ?1 ORDER BY h.id"
        ))?;
        let rows = stmt.query_map([article_id], highlight_from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Tous les surlignages, les plus récents d'abord.
    pub fn all_highlights(&self) -> DbResult<Vec<HighlightEntry>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COLUMNS}, a.title, a.url, a.source_id
             FROM highlights h JOIN articles a ON a.id = h.article_id
             ORDER BY h.created_at DESC, h.id DESC LIMIT ?1"
        ))?;
        let rows = stmt.query_map([MAX_HIGHLIGHTS], |row| {
            Ok(HighlightEntry {
                highlight: highlight_from_row(row)?,
                article_title: row.get(5)?,
                article_url: row.get(6)?,
                source_id: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Surligne un passage d'un article (texte déjà validé) ; `None` si
    /// l'article n'existe pas ou si une borne est atteinte.
    pub fn add_highlight(
        &self,
        article_id: i64,
        quote: &str,
        note: &str,
        now: i64,
    ) -> DbResult<Option<Highlight>> {
        let n = self
            .conn
            .prepare_cached(
                "INSERT INTO highlights (article_id, quote, note, created_at)
                 SELECT ?1, ?2, ?3, ?4
                 WHERE EXISTS (SELECT 1 FROM articles WHERE id = ?1)
                   AND (SELECT count(*) FROM highlights WHERE article_id = ?1) < ?5
                   AND (SELECT count(*) FROM highlights) < ?6",
            )?
            .execute(params![
                article_id,
                quote,
                note,
                now,
                MAX_HIGHLIGHTS_PER_ARTICLE,
                MAX_HIGHLIGHTS
            ])?;
        Ok((n > 0).then(|| Highlight {
            id: self.conn.last_insert_rowid(),
            article_id,
            quote: quote.to_owned(),
            note: note.to_owned(),
            created_at: now,
        }))
    }

    /// Change la note d'un surlignage ; `false` s'il n'existe pas.
    pub fn set_highlight_note(&self, id: i64, note: &str) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("UPDATE highlights SET note = ?2 WHERE id = ?1")?
            .execute(params![id, note])?;
        Ok(n > 0)
    }

    /// Efface un surlignage ; `false` s'il n'existe pas.
    pub fn delete_highlight(&self, id: i64) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("DELETE FROM highlights WHERE id = ?1")?
            .execute([id])?;
        Ok(n > 0)
    }
}
