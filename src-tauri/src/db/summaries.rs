//! Résumés d'articles écrits par un modèle, gardés pour ne pas le redemander
//! (TAY-58). Un par article, effacé avec lui ; `MAX_ARTICLE_SUMMARIES` au plus.

use rusqlite::{OptionalExtension, params};

use super::{AiProvider, Database, DbResult};

/// Résumés gardés au plus ; au-delà, les plus anciens sont oubliés.
pub const MAX_ARTICLE_SUMMARIES: u32 = 2_000;

/// Résumé gardé d'un article.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSummary {
    pub provider: AiProvider,
    pub text: String,
    pub truncated: bool,
}

impl Database {
    /// Le résumé gardé d'un article, s'il a été écrit d'après la même demande
    /// (même modèle, même texte envoyé : `fingerprint`).
    pub fn article_summary(
        &self,
        article_id: i64,
        fingerprint: &str,
    ) -> DbResult<Option<StoredSummary>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT provider, text, truncated FROM article_summaries
                 WHERE article_id = ?1 AND fingerprint = ?2",
            )?
            .query_row(params![article_id, fingerprint], |row| {
                Ok(StoredSummary {
                    provider: AiProvider::from_db(Some(&row.get::<_, String>(0)?)),
                    text: row.get(1)?,
                    truncated: row.get(2)?,
                })
            })
            .optional()?)
    }

    /// Garde le résumé d'un article, à la place du précédent, et oublie les plus
    /// anciens au-delà de `MAX_ARTICLE_SUMMARIES`. Un article supprimé entre-temps
    /// n'est pas gardé.
    #[allow(clippy::too_many_arguments)]
    pub fn save_article_summary(
        &self,
        article_id: i64,
        provider: AiProvider,
        model: &str,
        fingerprint: &str,
        summary: (&str, bool),
        now: i64,
    ) -> DbResult<()> {
        let (text, truncated) = summary;
        self.conn
            .prepare_cached(
                "INSERT OR REPLACE INTO article_summaries
                    (article_id, provider, model, fingerprint, text, truncated, written_at)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7 WHERE EXISTS (SELECT 1 FROM articles WHERE id = ?1)",
            )?
            .execute(params![
                article_id,
                provider.as_db(),
                model,
                fingerprint,
                text,
                truncated,
                now
            ])?;
        self.conn
            .prepare_cached(
                "DELETE FROM article_summaries WHERE article_id IN (
                    SELECT article_id FROM article_summaries
                    ORDER BY written_at DESC, article_id DESC LIMIT -1 OFFSET ?1)",
            )?
            .execute([MAX_ARTICLE_SUMMARIES])?;
        Ok(())
    }
}
