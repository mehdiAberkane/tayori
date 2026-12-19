//! Filtres du fil d'articles, écrits en conditions SQL constantes.

use super::products::MATCHES_PRODUCT;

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
    /// Seulement ceux-là, et encore à traiter (TAY-68).
    pub pending_only: bool,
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
    /// Seulement ceux-là, et encore à traiter (TAY-68).
    pub pending_only: bool,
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
            pending_only: false,
        }
    }
}

/// Conditions SQL (paramètres nommés, jamais de valeur dans le texte) d'un filtre.
pub(super) struct FilterSql {
    pub(super) conditions: Vec<&'static str>,
    pub(super) params: Vec<(&'static str, Box<dyn rusqlite::ToSql>)>,
}

impl FilterSql {
    /// `None` : la recherche ne peut rien trouver (que de la ponctuation).
    pub(super) fn new(filter: &ArticleFilter) -> Option<Self> {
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
        if filter.products_only || filter.pending_only {
            sql.conditions.push(MATCHES_PRODUCT);
        }
        if filter.pending_only {
            sql.conditions.push("triage IS NULL");
        }
        if let Some(search) = filter.search.filter(|s| !s.trim().is_empty()) {
            let fts = fts_query(search)?;
            sql.conditions
                .push("id IN (SELECT rowid FROM articles_fts WHERE articles_fts MATCH :search)");
            sql.params.push((":search", Box::new(fts)));
        }
        Some(sql)
    }

    pub(super) fn params(&self) -> Vec<(&str, &dyn rusqlite::ToSql)> {
        self.params.iter().map(|(k, v)| (*k, v.as_ref())).collect()
    }
}

/// Nombre maximal de mots pris en compte dans une recherche.
const MAX_SEARCH_TERMS: usize = 16;

/// Longueur sous laquelle un mot est cherché entier et non comme début de mot :
/// « a* » rapporterait presque toute la base (TAY-56).
const MIN_PREFIX_CHARS: usize = 3;

/// Transforme une saisie libre en requête FTS5 sûre : seuls les mots (lettres
/// et chiffres) sont gardés, chacun entre guillemets et cherché comme début de
/// mot s'il a au moins `MIN_PREFIX_CHARS` caractères, entier sinon ; tous
/// doivent être présents. Les caractères de syntaxe FTS saisis
/// (`"`, `*`, `:`, `^`, `(`, `-`, NEAR, AND, OR…) ne sont donc jamais
/// interprétés. `None` s'il ne reste aucun mot.
pub fn fts_query(input: &str) -> Option<String> {
    let terms: Vec<String> = input
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .take(MAX_SEARCH_TERMS)
        .map(|t| {
            if t.chars().count() < MIN_PREFIX_CHARS {
                format!("\"{t}\"")
            } else {
                format!("\"{t}\"*")
            }
        })
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}
