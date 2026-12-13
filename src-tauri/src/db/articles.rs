use rusqlite::{OptionalExtension, Row, params};
use serde::Serialize;

use super::products::{MATCHES_PRODUCT, write_affected};
use super::{Database, DbResult};
use crate::kinds::vulns::{Advisory, Severity, cited_cves};
use crate::products::Affected;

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
    /// Sévérité et scores donnés par une base de vulnérabilités.
    pub advisory: Option<Advisory>,
    /// Produits touchés, nommés par une base de vulnérabilités.
    pub affected: Vec<Affected>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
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
    pub severity: Option<Severity>,
    /// Score CVSS, de 0 à 10.
    pub cvss: Option<f64>,
    /// Probabilité d'exploitation (EPSS), de 0 à 1.
    pub epss: Option<f64>,
    /// L'article cite une faille du catalogue KEV.
    pub exploited: bool,
    /// Produits surveillés touchés par cet avis.
    pub products: Vec<String>,
    /// Mots-clés suivis trouvés dans l'article (rempli par la commande).
    pub watched: Vec<String>,
    /// Mot-clé masqué trouvé : l'article est replié (rempli par la commande).
    pub muted_by: Option<String>,
}

/// Quels articles : tous, ceux d'une source, ou ceux d'une catégorie
/// (`Category(None)` : les sources sans catégorie).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ArticleScope {
    #[default]
    All,
    Source(i64),
    Category(Option<i64>),
    /// Les articles gardés « à lire plus tard ».
    Kept,
}

/// Une page d'articles, du plus récent au plus ancien.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArticleQuery {
    pub scope: ArticleScope,
    pub unread_only: bool,
    /// Texte cherché (titre, résumé, contenu), tel que saisi.
    pub search: Option<String>,
    /// Articles classés à partir de cette date (secondes Unix).
    pub since: Option<i64>,
    /// Seulement les articles qui citent une faille exploitée.
    pub exploited_only: bool,
    /// Seulement les articles qui touchent un produit surveillé.
    pub products_only: bool,
    /// Articles strictement après ce curseur `(sort_at, id)` dans l'ordre de la liste.
    pub before: Option<(i64, i64)>,
    pub limit: u32,
}

/// Ce qui délimite les articles affichés, pour la liste comme pour
/// « Tout marquer comme lu » : les deux doivent toucher les mêmes articles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArticleFilter<'a> {
    pub scope: ArticleScope,
    /// Texte cherché, tel que saisi.
    pub search: Option<&'a str>,
    /// Articles classés à partir de cette date (secondes Unix).
    pub since: Option<i64>,
    /// Seulement les articles qui citent une faille exploitée.
    pub exploited_only: bool,
    /// Seulement les articles qui touchent un produit surveillé.
    pub products_only: bool,
}

impl ArticleFilter<'_> {
    /// Tout le périmètre, sans recherche ni période.
    pub fn scope(scope: ArticleScope) -> Self {
        Self {
            scope,
            search: None,
            since: None,
            exploited_only: false,
            products_only: false,
        }
    }
}

/// Conditions SQL (paramètres nommés, jamais de valeur dans le texte) d'un filtre.
struct FilterSql {
    conditions: Vec<&'static str>,
    params: Vec<(&'static str, Box<dyn rusqlite::ToSql>)>,
}

impl FilterSql {
    /// `None` : la recherche ne peut rien trouver (que de la ponctuation).
    fn new(filter: &ArticleFilter) -> Option<Self> {
        let mut sql = Self {
            conditions: Vec::new(),
            params: Vec::new(),
        };
        match filter.scope {
            ArticleScope::All => {}
            ArticleScope::Kept => sql.conditions.push("is_kept = 1"),
            ArticleScope::Source(id) => {
                sql.conditions.push("source_id = :scope");
                sql.params.push((":scope", Box::new(id)));
            }
            ArticleScope::Category(id) => {
                sql.conditions
                    .push("source_id IN (SELECT id FROM sources WHERE category_id IS :scope)");
                sql.params.push((":scope", Box::new(id)));
            }
        }
        if let Some(since) = filter.since {
            sql.conditions.push("sort_at >= :since");
            sql.params.push((":since", Box::new(since)));
        }
        if filter.exploited_only {
            sql.conditions.push(
                "id IN (SELECT article_id FROM article_cves
                        WHERE cve IN (SELECT cve FROM exploited_cves))",
            );
        }
        if filter.products_only {
            sql.conditions.push(MATCHES_PRODUCT);
        }
        if let Some(search) = filter.search.filter(|s| !s.trim().is_empty()) {
            let fts = fts_query(search)?;
            sql.conditions
                .push("id IN (SELECT rowid FROM articles_fts WHERE articles_fts MATCH :search)");
            sql.params.push((":search", Box::new(fts)));
        }
        Some(sql)
    }

    fn params(&self) -> Vec<(&str, &dyn rusqlite::ToSql)> {
        self.params.iter().map(|(k, v)| (*k, v.as_ref())).collect()
    }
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
    /// Articles gardés « à lire plus tard ».
    pub kept: u64,
}

/// Nombre maximal de mots pris en compte dans une recherche.
const MAX_SEARCH_TERMS: usize = 16;

/// Transforme une saisie libre en requête FTS5 sûre : seuls les mots (lettres
/// et chiffres) sont gardés, chacun entre guillemets et cherché comme début de
/// mot ; tous doivent être présents. Les caractères de syntaxe FTS saisis
/// (`"`, `*`, `:`, `^`, `(`, `-`, NEAR, AND, OR…) ne sont donc jamais
/// interprétés. `None` s'il ne reste aucun mot.
pub fn fts_query(input: &str) -> Option<String> {
    let terms: Vec<String> = input
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .take(MAX_SEARCH_TERMS)
        .map(|t| format!("\"{t}\"*"))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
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
    /// Articles laissés de côté : le nombre de nouveaux par passage est atteint.
    pub postponed: usize,
}

fn non_blank(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

/// Longueur d'un identifiant ou d'une adresse d'article ; au-delà, la valeur est
/// ignorée (elle est aussi recopiée dans la trace des articles supprimés).
pub(super) const MAX_IDENTITY_BYTES: usize = 4096;

fn identity(value: Option<&str>) -> Option<&str> {
    non_blank(value).filter(|v| v.len() <= MAX_IDENTITY_BYTES)
}

/// Clé qui reconnaît un article d'une même source : son identifiant de flux,
/// ou à défaut son adresse. Les deux espaces de noms sont séparés par un préfixe
/// pour qu'un guid ne puisse pas se confondre avec une adresse.
pub(super) fn dedup_key(article: &NewArticle) -> Option<String> {
    if let Some(guid) = identity(article.guid.as_deref()) {
        return Some(format!("guid:{guid}"));
    }
    identity(article.url.as_deref()).map(|url| format!("url:{url}"))
}

/// Date de classement : la date de publication, sans dépasser la date de
/// réception (un flux qui annonce une date future ne reste pas en tête), ou la
/// date de réception quand le flux n'en donne pas.
pub(super) fn sort_at(published_at: Option<i64>, received_at: i64) -> i64 {
    published_at.map_or(received_at, |p| p.min(received_at))
}

/// Longueur de contenu indexée pour la recherche.
pub(super) const MAX_INDEXED_CHARS: usize = 50_000;

/// Texte de recherche du contenu de chaque article, dans l'ordre : texte brut
/// seulement (le HTML est retiré).
pub fn index_texts(articles: &[NewArticle]) -> Vec<String> {
    articles
        .iter()
        .map(|article| {
            article
                .content
                .as_deref()
                .map(|c| crate::feeds::clean_text_max(c, MAX_INDEXED_CHARS))
                .unwrap_or_default()
        })
        .collect()
}

const ARTICLE_COLUMNS: &str = "id, source_id, guid, url, title, summary, author, published_at, received_at, is_read, is_kept, sort_at,
     severity, cvss, epss,
     EXISTS (SELECT 1 FROM article_cves c JOIN exploited_cves e ON e.cve = c.cve
             WHERE c.article_id = articles.id)";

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
        severity: row
            .get::<_, Option<String>>(12)?
            .and_then(|s| Severity::parse(&s)),
        cvss: row.get(13)?,
        epss: row.get(14)?,
        exploited: row.get(15)?,
        products: Vec::new(),
        watched: Vec::new(),
        muted_by: None,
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
        self.insert_indexed(
            source_id,
            articles,
            &index_texts(articles),
            received_at,
            usize::MAX,
        )
    }

    /// Comme `insert_articles`, avec les textes de recherche (`index_texts`)
    /// déjà préparés : rien n'est analysé pendant que la base est verrouillée.
    /// Au plus `max_new` nouveaux articles sont écrits ; les autres attendent un
    /// prochain passage.
    pub fn insert_indexed(
        &mut self,
        source_id: i64,
        articles: &[NewArticle],
        index_texts: &[String],
        received_at: i64,
        max_new: usize,
    ) -> DbResult<InsertReport> {
        let mut report = InsertReport::default();
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO articles
                    (source_id, dedup_key, guid, url, title, summary, author,
                     published_at, received_at, sort_at, content, severity, cvss, epss)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14
                 WHERE NOT EXISTS (
                     SELECT 1 FROM purged_articles WHERE source_id = ?1 AND dedup_key = ?2
                 )
                 ON CONFLICT (source_id, dedup_key) DO NOTHING",
            )?;
            let mut fts = tx.prepare_cached(
                "INSERT INTO articles_fts (rowid, title, summary, body) VALUES (?1, ?2, ?3, ?4)",
            )?;
            let mut cite = tx.prepare_cached(
                "INSERT OR IGNORE INTO article_cves (article_id, cve) VALUES (?1, ?2)",
            )?;
            // Les scores arrivent ou changent après la publication.
            let mut rescore = tx.prepare_cached(
                "UPDATE articles SET severity = ?3, cvss = ?4, epss = ?5
                 WHERE source_id = ?1 AND dedup_key = ?2
                   AND (severity IS NOT ?3 OR cvss IS NOT ?4 OR epss IS NOT ?5)",
            )?;
            let mut known = tx.prepare_cached(
                "SELECT id FROM articles WHERE source_id = ?1 AND dedup_key = ?2",
            )?;
            for (position, article) in articles.iter().enumerate() {
                if report.inserted >= max_new {
                    report.postponed = articles.len() - position;
                    break;
                }
                let Some(key) = dedup_key(article) else {
                    report.without_identity += 1;
                    continue;
                };
                let advisory = article.advisory.unwrap_or_default();
                let severity = advisory.severity.map(Severity::as_str);
                let written = stmt.execute(params![
                    source_id,
                    key,
                    identity(article.guid.as_deref()),
                    identity(article.url.as_deref()),
                    article.title,
                    article.summary,
                    article.author,
                    article.published_at,
                    received_at,
                    sort_at(article.published_at, received_at),
                    article.content,
                    severity,
                    advisory.cvss,
                    advisory.epss,
                ])?;
                if written == 0 {
                    report.already_known += 1;
                    if article.advisory.is_some() {
                        rescore.execute(params![
                            source_id,
                            key,
                            severity,
                            advisory.cvss,
                            advisory.epss
                        ])?;
                    }
                    if !article.affected.is_empty() {
                        let id: Option<i64> = known
                            .query_row(params![source_id, key], |r| r.get(0))
                            .optional()?;
                        if let Some(id) = id {
                            write_affected(&tx, id, &article.affected)?;
                        }
                    }
                } else {
                    report.inserted += 1;
                    let id = tx.last_insert_rowid();
                    let summary = article.summary.as_deref().unwrap_or("");
                    let body = index_texts.get(position).map_or("", String::as_str);
                    fts.execute(params![id, article.title, summary, body])?;
                    for cve in cited_cves(&[&article.title, summary, body]) {
                        cite.execute(params![id, cve])?;
                    }
                    if !article.affected.is_empty() {
                        write_affected(&tx, id, &article.affected)?;
                    }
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
    /// coût constant quelle que soit la profondeur.
    ///
    /// La requête est assemblée à partir de fragments constants selon les
    /// filtres présents ; toutes les valeurs (recherche comprise) sont liées
    /// comme paramètres, jamais écrites dans le SQL.
    pub fn list_articles_page(&self, query: &ArticleQuery) -> DbResult<Vec<Article>> {
        let filter = ArticleFilter {
            scope: query.scope,
            search: query.search.as_deref(),
            since: query.since,
            exploited_only: query.exploited_only,
            products_only: query.products_only,
        };
        let Some(mut sql) = FilterSql::new(&filter) else {
            return Ok(Vec::new());
        };
        let (before_sort, before_id) = query.before.unwrap_or((i64::MAX, i64::MAX));
        sql.conditions
            .push("(sort_at, id) < (:before_sort, :before_id)");
        sql.params.push((":before_sort", Box::new(before_sort)));
        sql.params.push((":before_id", Box::new(before_id)));
        sql.params.push((":limit", Box::new(query.limit)));
        if query.unread_only {
            sql.conditions.push("is_read = 0");
        }
        let text = format!(
            "SELECT {ARTICLE_COLUMNS} FROM articles WHERE {}
             ORDER BY sort_at DESC, id DESC LIMIT :limit",
            sql.conditions.join(" AND ")
        );
        let mut stmt = self.conn.prepare_cached(&text)?;
        let mut rows = stmt
            .query_map(sql.params().as_slice(), article_from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        self.mark_products(&mut rows)?;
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
        let kept: i64 = self
            .conn
            .prepare_cached("SELECT COUNT(*) FROM articles WHERE is_kept = 1")?
            .query_row([], |row| row.get(0))?;
        Ok(UnreadCounts {
            total: by_source.iter().map(|c| c.count).sum(),
            by_source,
            kept: kept.unsigned_abs(),
        })
    }

    /// Marque comme lus les articles qui correspondent au filtre affiché
    /// (périmètre, recherche, période), reçus au plus tard à `received_before` :
    /// ceux arrivés après n'ont pas encore été vus.
    pub fn mark_all_read(&self, filter: &ArticleFilter, received_before: i64) -> DbResult<u64> {
        let Some(mut sql) = FilterSql::new(filter) else {
            return Ok(0);
        };
        sql.conditions.push("is_read = 0");
        sql.conditions.push("received_at <= :received_before");
        sql.params
            .push((":received_before", Box::new(received_before)));
        let text = format!(
            "UPDATE articles SET is_read = 1 WHERE {}",
            sql.conditions.join(" AND ")
        );
        let n = self
            .conn
            .prepare_cached(&text)?
            .execute(sql.params().as_slice())?;
        Ok(n as u64)
    }

    pub fn get_article(&self, article_id: i64) -> DbResult<Option<Article>> {
        let mut article = self
            .conn
            .prepare_cached(&format!(
                "SELECT {ARTICLE_COLUMNS} FROM articles WHERE id = ?1"
            ))?
            .query_row(params![article_id], article_from_row)
            .optional()?;
        self.mark_products(article.as_mut_slice())?;
        Ok(article)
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
