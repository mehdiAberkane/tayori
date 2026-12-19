//! Article entier chargé depuis sa page, à la place de l'extrait du flux.

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use super::{Database, DbResult};

/// Ce que le lecteur peut faire pour afficher l'article en entier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FullText {
    /// Pas d'adresse, ou avis d'une base de vulnérabilités.
    Unavailable,
    /// À la demande.
    Available,
    /// La source est réglée pour charger l'article dès l'ouverture.
    Automatic,
    Loaded,
}

impl Database {
    pub fn full_text(&self, article_id: i64) -> DbResult<FullText> {
        let found = self
            .conn
            .prepare_cached(
                "SELECT a.is_full, s.load_full, a.url IS NULL OR s.is_vuln
                 FROM articles a JOIN sources s ON s.id = a.source_id WHERE a.id = ?1",
            )?
            .query_row([article_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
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
            tx.prepare_cached(
                "INSERT OR REPLACE INTO article_contents (article_id, content) VALUES (?1, ?2)",
            )?
            .execute(params![article_id, content])?;
            tx.execute("DELETE FROM articles_fts WHERE rowid = ?1", [article_id])?;
            tx.execute(
                "INSERT INTO articles_fts (rowid, title, summary, body)
                 SELECT id, title, coalesce(summary, ''), ?2 FROM articles WHERE id = ?1",
                params![article_id, index_text],
            )?;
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
