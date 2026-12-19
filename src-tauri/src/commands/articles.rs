//! Fil d'articles : pages, recherche, lu, gardé.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime, State};

use super::{AppDb, lock, now, read};
use crate::alerts::keywords::Matcher;
use crate::db::{
    Article, ArticleFilter, ArticleQuery, ArticleScope, Database, Triage, UnreadCounts,
};

/// Taille maximale d'une page d'articles.
pub const MAX_PAGE_SIZE: u32 = 500;

/// Périmètre du fil, tel qu'envoyé par la fenêtre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Scope {
    All,
    Source {
        id: i64,
    },
    /// `id` absent : les sources sans catégorie.
    Category {
        id: Option<i64>,
    },
    /// Les articles gardés « à lire plus tard ».
    Kept,
}

impl From<Scope> for ArticleScope {
    fn from(scope: Scope) -> Self {
        match scope {
            Scope::All => ArticleScope::All,
            Scope::Source { id } => ArticleScope::Source(id),
            Scope::Category { id } => ArticleScope::Category(id),
            Scope::Kept => ArticleScope::Kept,
        }
    }
}

impl From<ArticleScope> for Scope {
    fn from(scope: ArticleScope) -> Self {
        match scope {
            ArticleScope::All => Scope::All,
            ArticleScope::Source(id) => Scope::Source { id },
            ArticleScope::Category(id) => Scope::Category { id },
            ArticleScope::Kept => Scope::Kept,
        }
    }
}

/// Curseur de pagination : le dernier article de la page précédente.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cursor {
    pub sort_at: i64,
    pub id: i64,
}

/// Hors du fil de la fenêtre, comme les compteurs : la base peut être occupée un
/// moment par une restauration.
#[tauri::command(async)]
#[expect(
    clippy::too_many_arguments,
    reason = "un argument par filtre envoyé par la fenêtre"
)]
pub fn list_articles(
    db: State<'_, AppDb>,
    scope: Scope,
    unread_only: bool,
    before: Option<Cursor>,
    limit: u32,
    search: Option<String>,
    since: Option<i64>,
    exploited_only: bool,
    products_only: bool,
    pending_only: Option<bool>,
) -> Result<Vec<Article>, String> {
    let query = ArticleQuery {
        scope: scope.into(),
        unread_only,
        search: validate_search(search)?,
        since,
        exploited_only,
        products_only,
        pending_only: pending_only.unwrap_or(false),
        before: before.map(|c| (c.sort_at, c.id)),
        limit: limit.clamp(1, MAX_PAGE_SIZE),
    };
    let db = read(&db)?;
    let articles = db.list_articles_page(&query).map_err(|e| e.to_string())?;
    with_keywords(&db, articles)
}

/// Les autres articles du même groupe (la même annonce, vue par d'autres sources).
#[tauri::command(async)]
pub fn list_article_twins(db: State<'_, AppDb>, id: i64) -> Result<Vec<Article>, String> {
    let db = read(&db)?;
    let twins = db.article_twins(id).map_err(|e| e.to_string())?;
    with_keywords(&db, twins)
}

/// Signale les mots-clés suivis et masqués.
pub(super) fn with_keywords(
    db: &Database,
    mut articles: Vec<Article>,
) -> Result<Vec<Article>, String> {
    let matcher = Matcher::new(&db.list_keywords().map_err(|e| e.to_string())?);
    if !matcher.is_empty() {
        for article in &mut articles {
            let marks = matcher.marks(&article.title, article.summary.as_deref());
            article.watched = marks.watched;
            article.muted_by = marks.muted_by;
        }
    }
    Ok(articles)
}

/// Longueur maximale d'une recherche.
pub const MAX_SEARCH_CHARS: usize = 200;

/// Recherche saisie : vide → aucune ; longueur bornée.
pub fn validate_search(search: Option<String>) -> Result<Option<String>, String> {
    match search {
        Some(s) if s.chars().count() > MAX_SEARCH_CHARS => Err("recherche trop longue".to_owned()),
        Some(s) if s.trim().is_empty() => Ok(None),
        other => Ok(other),
    }
}

/// Note où en est un avis qui touche un produit surveillé (TAY-68).
#[tauri::command(async)]
pub fn set_article_triage(
    db: State<'_, AppDb>,
    id: i64,
    triage: Option<Triage>,
) -> Result<bool, String> {
    lock(&db)?.set_triage(id, triage).map_err(|e| e.to_string())
}

/// Garde un article « à lire plus tard », ou le retire.
#[tauri::command(async)]
pub fn set_article_kept(db: State<'_, AppDb>, id: i64, kept: bool) -> Result<bool, String> {
    lock(&db)?.set_kept(id, kept).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn unread_counts(db: State<'_, AppDb>) -> Result<UnreadCounts, String> {
    read(&db)?.unread_counts().map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn set_article_read<R: Runtime>(
    app: AppHandle<R>,
    db: State<'_, AppDb>,
    id: i64,
    read: bool,
) -> Result<bool, String> {
    let changed = lock(&db)?
        .set_read(id, read, now())
        .map_err(|e| e.to_string())?;
    crate::tray::update_unread(&app);
    Ok(changed)
}

/// Marque comme lus les articles d'une source, ou de toutes, déjà reçus.
#[tauri::command(async)]
#[expect(
    clippy::too_many_arguments,
    reason = "un argument par filtre envoyé par la fenêtre"
)]
pub fn mark_all_read<R: Runtime>(
    app: AppHandle<R>,
    db: State<'_, AppDb>,
    scope: Scope,
    search: Option<String>,
    since: Option<i64>,
    exploited_only: bool,
    products_only: bool,
    pending_only: Option<bool>,
) -> Result<u64, String> {
    // Les mêmes articles que ceux affichés : périmètre, recherche et période.
    let search = validate_search(search)?;
    let filter = ArticleFilter {
        scope: scope.into(),
        search: search.as_deref(),
        since,
        exploited_only,
        products_only,
        pending_only: pending_only.unwrap_or(false),
    };
    let n = lock(&db)?
        .mark_all_read(&filter, now())
        .map_err(|e| e.to_string())?;
    crate::tray::update_unread(&app);
    Ok(n)
}
