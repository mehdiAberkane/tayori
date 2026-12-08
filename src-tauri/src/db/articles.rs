use rusqlite::{OptionalExtension, Row, params};
use serde::Serialize;

use super::{Database, DbResult};

/// Article tel que lu dans un flux, avant enregistrement.
#[derive(Debug, Clone, Default)]
pub struct NewArticle {
    /// Identifiant donné par le flux (guid RSS, id Atom ou JSON Feed).
    pub guid: Option<String>,
    pub url: Option<String>,
    pub title: String,
    pub summary: Option<String>,
    pub author: Option<String>,
    /// Date de publication annoncée par le flux (secondes Unix).
    pub published_at: Option<i64>,
    /// Contenu HTML du flux, gardé brut : jamais affiché sans nettoyage.
    pub content: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Article {
    pub id: i64,
    pub source_id: i64,
    pub guid: Option<String>,
    pub url: Option<String>,
    pub title: String,
    pub summary: Option<String>,
    pub author: Option<String>,
    pub published_at: Option<i64>,
    pub received_at: i64,
    pub is_read: bool,
    pub is_kept: bool,
    /// Date de classement : avec `id`, sert de curseur pour la page suivante.
    pub sort_at: i64,
}

/// Quels articles : tous, ceux d'une source, ou ceux d'une catégorie
/// (`Category(None)` : les sources sans catégorie).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ArticleScope {
    #[default]
    All,
    Source(i64),
    Category(Option<i64>),
}

/// Une page d'articles, du plus récent au plus ancien.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ArticleQuery {
    pub scope: ArticleScope,
    pub unread_only: bool,
    /// Articles strictement après ce curseur `(sort_at, id)` dans l'ordre de la liste.
    pub before: Option<(i64, i64)>,
    pub limit: u32,
}

/// Nombre de non lus d'une source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnreadCount {
    pub source_id: i64,
    pub count: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnreadCounts {
    pub total: u64,
    pub by_source: Vec<UnreadCount>,
}

/// Bilan d'un enregistrement groupé.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InsertReport {
    /// Articles nouveaux.
    pub inserted: usize,
    /// Articles déjà connus, laissés tels quels (lu / gardé conservés).
    pub already_known: usize,
    /// Articles sans identifiant ni adresse : impossibles à reconnaître, ignorés.
    pub without_identity: usize,
}

fn non_blank(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

/// Clé qui reconnaît un article d'une même source : son identifiant de flux,
/// ou à défaut son adresse. Les deux espaces de noms sont séparés par un préfixe
/// pour qu'un guid ne puisse pas se confondre avec une adresse.
pub(super) fn dedup_key(article: &NewArticle) -> Option<String> {
    if let Some(guid) = non_blank(article.guid.as_deref()) {
        return Some(format!("guid:{guid}"));
    }
    non_blank(article.url.as_deref()).map(|url| format!("url:{url}"))
}

/// Date de classement : la date de publication, sans dépasser la date de
/// réception (un flux qui annonce une date future ne reste pas en tête), ou la
/// date de réception quand le flux n'en donne pas.
pub(super) fn sort_at(published_at: Option<i64>, received_at: i64) -> i64 {
    published_at.map_or(received_at, |p| p.min(received_at))
}

const ARTICLE_COLUMNS: &str = "id, source_id, guid, url, title, summary, author, published_at, received_at, is_read, is_kept, sort_at";

fn article_from_row(row: &Row<'_>) -> rusqlite::Result<Article> {
    Ok(Article {
        id: row.get(0)?,
        source_id: row.get(1)?,
        guid: row.get(2)?,
        url: row.get(3)?,
        title: row.get(4)?,
        summary: row.get(5)?,
        author: row.get(6)?,
        published_at: row.get(7)?,
        received_at: row.get(8)?,
        is_read: row.get(9)?,
        is_kept: row.get(10)?,
        sort_at: row.get(11)?,
    })
}

impl Database {
    /// Enregistre les articles d'une source en une seule transaction : soit tous
    /// les nouveaux sont écrits, soit aucun. Un article déjà connu n'est pas
    /// dupliqué et garde son état lu / gardé.
    pub fn insert_articles(
        &mut self,
        source_id: i64,
        articles: &[NewArticle],
        received_at: i64,
    ) -> DbResult<InsertReport> {
        let mut report = InsertReport::default();
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO articles
                    (source_id, dedup_key, guid, url, title, summary, author,
                     published_at, received_at, sort_at, content)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11
                 WHERE NOT EXISTS (
                     SELECT 1 FROM purged_articles WHERE source_id = ?1 AND dedup_key = ?2
                 )
                 ON CONFLICT (source_id, dedup_key) DO NOTHING",
            )?;
            for article in articles {
                let Some(key) = dedup_key(article) else {
                    report.without_identity += 1;
                    continue;
                };
                let written = stmt.execute(params![
                    source_id,
                    key,
                    non_blank(article.guid.as_deref()),
                    non_blank(article.url.as_deref()),
                    article.title,
                    article.summary,
                    article.author,
                    article.published_at,
                    received_at,
                    sort_at(article.published_at, received_at),
                    article.content,
                ])?;
                if written == 0 {
                    report.already_known += 1;
                } else {
                    report.inserted += 1;
                }
            }
        }
        tx.commit()?;
        Ok(report)
    }

    /// Articles du plus récent au plus ancien, toutes sources ou une seule.
    pub fn list_articles(&self, source_id: Option<i64>, limit: u32) -> DbResult<Vec<Article>> {
        self.list_articles_page(&ArticleQuery {
            scope: source_id.map_or(ArticleScope::All, ArticleScope::Source),
            limit,
            ..ArticleQuery::default()
        })
    }

    /// Une page d'articles. La pagination par curseur `(sort_at, id)` garde un
    /// coût constant quelle que soit la profondeur, et deux requêtes distinctes
    /// (toutes sources / une source) utilisent chacune leur index.
    pub fn list_articles_page(&self, query: &ArticleQuery) -> DbResult<Vec<Article>> {
        let (before_sort, before_id) = query.before.unwrap_or((i64::MAX, i64::MAX));
        let unread_only = i64::from(query.unread_only);
        let rows = match query.scope {
            ArticleScope::All => {
                let mut stmt = self.conn.prepare_cached(&format!(
                    "SELECT {ARTICLE_COLUMNS} FROM articles
                     WHERE (sort_at, id) < (?1, ?2) AND (?3 = 0 OR is_read = 0)
                     ORDER BY sort_at DESC, id DESC LIMIT ?4"
                ))?;
                stmt.query_map(
                    params![before_sort, before_id, unread_only, query.limit],
                    article_from_row,
                )?
                .collect::<Result<Vec<_>, _>>()?
            }
            ArticleScope::Category(category_id) => {
                let mut stmt = self.conn.prepare_cached(&format!(
                    "SELECT {ARTICLE_COLUMNS} FROM articles
                     WHERE source_id IN (SELECT id FROM sources WHERE category_id IS ?5)
                       AND (sort_at, id) < (?1, ?2) AND (?3 = 0 OR is_read = 0)
                     ORDER BY sort_at DESC, id DESC LIMIT ?4"
                ))?;
                stmt.query_map(
                    params![
                        before_sort,
                        before_id,
                        unread_only,
                        query.limit,
                        category_id
                    ],
                    article_from_row,
                )?
                .collect::<Result<Vec<_>, _>>()?
            }
            ArticleScope::Source(source_id) => {
                let mut stmt = self.conn.prepare_cached(&format!(
                    "SELECT {ARTICLE_COLUMNS} FROM articles
                     WHERE source_id = ?5 AND (sort_at, id) < (?1, ?2)
                       AND (?3 = 0 OR is_read = 0)
                     ORDER BY sort_at DESC, id DESC LIMIT ?4"
                ))?;
                stmt.query_map(
                    params![before_sort, before_id, unread_only, query.limit, source_id],
                    article_from_row,
                )?
                .collect::<Result<Vec<_>, _>>()?
            }
        };
        Ok(rows)
    }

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
        Ok(UnreadCounts {
            total: by_source.iter().map(|c| c.count).sum(),
            by_source,
        })
    }

    /// Marque comme lus les articles du périmètre reçus au plus tard à
    /// `received_before` : ceux arrivés après n'ont pas encore été vus.
    pub fn mark_all_read(&self, scope: ArticleScope, received_before: i64) -> DbResult<u64> {
        let n = match scope {
            ArticleScope::All => self
                .conn
                .prepare_cached(
                    "UPDATE articles SET is_read = 1 WHERE is_read = 0 AND received_at <= ?1",
                )?
                .execute(params![received_before])?,
            ArticleScope::Source(source_id) => self
                .conn
                .prepare_cached(
                    "UPDATE articles SET is_read = 1
                     WHERE is_read = 0 AND received_at <= ?1 AND source_id = ?2",
                )?
                .execute(params![received_before, source_id])?,
            ArticleScope::Category(category_id) => self
                .conn
                .prepare_cached(
                    "UPDATE articles SET is_read = 1
                     WHERE is_read = 0 AND received_at <= ?1
                       AND source_id IN (SELECT id FROM sources WHERE category_id IS ?2)",
                )?
                .execute(params![received_before, category_id])?,
        };
        Ok(n as u64)
    }

    pub fn get_article(&self, article_id: i64) -> DbResult<Option<Article>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {ARTICLE_COLUMNS} FROM articles WHERE id = ?1"
            ))?
            .query_row(params![article_id], article_from_row)
            .optional()?)
    }

    /// Contenu HTML brut (non fiable) et adresse d'un article ; `None` s'il
    /// n'existe pas.
    pub fn article_content(
        &self,
        article_id: i64,
    ) -> DbResult<Option<(Option<String>, Option<String>)>> {
        Ok(self
            .conn
            .prepare_cached("SELECT content, url FROM articles WHERE id = ?1")?
            .query_row(params![article_id], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?)
    }

    /// Adresse d'un article, telle qu'enregistrée.
    pub fn article_url(&self, article_id: i64) -> DbResult<Option<Option<String>>> {
        Ok(self
            .conn
            .prepare_cached("SELECT url FROM articles WHERE id = ?1")?
            .query_row(params![article_id], |row| row.get(0))
            .optional()?)
    }

    pub fn count_articles(&self, source_id: Option<i64>) -> DbResult<u64> {
        let count: i64 = self
            .conn
            .prepare_cached("SELECT COUNT(*) FROM articles WHERE ?1 IS NULL OR source_id = ?1")?
            .query_row(params![source_id], |row| row.get(0))?;
        // COUNT(*) n'est jamais négatif.
        Ok(count.unsigned_abs())
    }

    pub fn set_read(&self, article_id: i64, read: bool) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("UPDATE articles SET is_read = ?2 WHERE id = ?1")?
            .execute(params![article_id, read])?;
        Ok(n > 0)
    }

    pub fn set_kept(&self, article_id: i64, kept: bool) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("UPDATE articles SET is_kept = ?2 WHERE id = ?1")?
            .execute(params![article_id, kept])?;
        Ok(n > 0)
    }
}
