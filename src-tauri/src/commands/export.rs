//! Export d'articles en Markdown, dans un fichier choisi par l'utilisateur.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime, State};

use super::articles::{MAX_PAGE_SIZE, Scope, validate_search, with_keywords};
use super::reader::sanitized;
use super::transfer::{save_file, write_file};
use super::{AppDb, lock, now};
use crate::db::{ArticleQuery, Database};
use crate::markdown::{self, Clock, Selection};

const LABEL: &str = "Markdown";
const EXTENSIONS: &[&str] = &["md"];

/// Les filtres du fil : on exporte ce qui est affiché.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportFilter {
    pub scope: Scope,
    pub unread_only: bool,
    pub search: Option<String>,
    pub since: Option<i64>,
    pub exploited_only: bool,
    pub products_only: bool,
    #[serde(default)]
    pub pending_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportReport {
    /// Articles écrits dans le fichier.
    pub articles: usize,
    /// Il y en avait plus que la limite : les plus anciens n'y sont pas.
    pub truncated: bool,
}

/// Texte du fichier pour les articles qui correspondent au filtre. Les articles
/// repliés par un mot-clé masqué n'y sont pas, sauf ceux qu'on a gardés.
pub(crate) fn selection(
    db: &Database,
    filter: ExportFilter,
    clock: Clock,
) -> Result<(String, ExportReport), String> {
    let search = validate_search(filter.search)?;
    let limit = MAX_PAGE_SIZE as usize;
    let query = ArticleQuery {
        scope: filter.scope.into(),
        unread_only: filter.unread_only,
        search: search.clone(),
        since: filter.since,
        exploited_only: filter.exploited_only,
        products_only: filter.products_only,
        pending_only: filter.pending_only,
        before: None,
        // Un de plus que la limite, pour savoir s'il en reste.
        limit: MAX_PAGE_SIZE + 1,
    };
    let mut articles = db.list_articles_page(&query).map_err(|e| e.to_string())?;
    let truncated = articles.len() > limit;
    articles.truncate(limit);
    let mut articles = with_keywords(db, articles)?;
    articles.retain(|a| a.muted_by.is_none() || a.is_kept);
    if articles.is_empty() {
        return Err("aucun article à exporter".to_owned());
    }
    let sources = db.list_sources().map_err(|e| e.to_string())?;
    let categories = db.list_categories().map_err(|e| e.to_string())?;
    let title = match filter.scope {
        Scope::All => "Tous les articles",
        Scope::Kept => "À lire plus tard",
        Scope::Source { id } => sources
            .iter()
            .find(|s| s.id == id)
            .map_or("Articles", |s| s.title.as_str()),
        Scope::Category { id: None } => "Sans catégorie",
        Scope::Category { id: Some(id) } => categories
            .iter()
            .find(|c| c.id == id)
            .map_or("Articles", |c| c.name.as_str()),
    };
    let text = markdown::selection_markdown(
        &Selection {
            title,
            search: search.as_deref(),
            articles: &articles,
            sources: &sources,
            categories: &categories,
            by_category: !categories.is_empty() && matches!(filter.scope, Scope::All | Scope::Kept),
            truncated,
        },
        clock,
    );
    let report = ExportReport {
        articles: articles.len(),
        truncated,
    };
    Ok((text, report))
}

/// Texte et nom de fichier proposé pour un article entier.
pub(crate) fn single(db: &Database, id: i64, clock: Clock) -> Result<(String, String), String> {
    let content = sanitized(db, id)?;
    let article = db
        .get_article(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "cet article n'existe plus".to_owned())?;
    let sources = db.list_sources().map_err(|e| e.to_string())?;
    let source = sources
        .iter()
        .find(|s| s.id == article.source_id)
        .map(|s| s.title.as_str());
    let highlights = db.article_highlights(id).map_err(|e| e.to_string())?;
    let text = markdown::article_markdown(&article, source, &content, &highlights, clock);
    Ok((text, format!("{}.md", markdown::file_stem(&article.title))))
}

/// Exporte les articles affichés ; `None` si la fenêtre « Enregistrer » est annulée.
/// `utc_offset` : décalage horaire de la fenêtre, en minutes.
#[tauri::command]
pub async fn export_articles<R: Runtime>(
    app: AppHandle<R>,
    db: State<'_, AppDb>,
    filter: ExportFilter,
    utc_offset: i32,
) -> Result<Option<ExportReport>, String> {
    let clock = Clock::new(now(), utc_offset);
    let (text, report) = {
        let db = lock(&db)?;
        selection(&db, filter, clock)?
    };
    let name = format!("tayori-{}.md", clock.today());
    let Some(path) = save_file(&app, &name, LABEL, EXTENSIONS).await else {
        return Ok(None);
    };
    write_file(&path, &text)?;
    Ok(Some(report))
}

/// Exporte un article et son contenu ; `false` si annulé.
#[tauri::command]
pub async fn export_article<R: Runtime>(
    app: AppHandle<R>,
    db: State<'_, AppDb>,
    id: i64,
    utc_offset: i32,
) -> Result<bool, String> {
    let (text, name) = {
        let db = lock(&db)?;
        single(&db, id, Clock::new(now(), utc_offset))?
    };
    let Some(path) = save_file(&app, &name, LABEL, EXTENSIONS).await else {
        return Ok(false);
    };
    write_file(&path, &text)?;
    Ok(true)
}
