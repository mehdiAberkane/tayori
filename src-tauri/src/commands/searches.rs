//! Recherches enregistrées dans la barre latérale (TAY-66).

use serde::Serialize;
use tauri::State;

use super::articles::{Scope, validate_search};
use super::{AppDb, lock, now, read};
use crate::db::{ArticleFilter, Database, MAX_SAVED_SEARCHES, SavedSearch};

/// Longueur maximale du nom d'une recherche enregistrée.
pub const MAX_SAVED_NAME_CHARS: usize = 80;

/// Une recherche enregistrée et ses non-lus, pour la fenêtre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSearchView {
    pub id: i64,
    pub name: String,
    pub search: String,
    pub scope: Scope,
    pub exploited_only: bool,
    pub products_only: bool,
    pub unread: u64,
}

fn view(db: &Database, saved: SavedSearch) -> Result<SavedSearchView, String> {
    let unread = db
        .count_unread(&ArticleFilter {
            scope: saved.scope,
            search: Some(saved.search.as_str()).filter(|s| !s.trim().is_empty()),
            since: None,
            exploited_only: saved.exploited_only,
            products_only: saved.products_only,
            pending_only: false,
        })
        .map_err(|e| e.to_string())?;
    Ok(SavedSearchView {
        id: saved.id,
        name: saved.name,
        search: saved.search,
        scope: saved.scope.into(),
        exploited_only: saved.exploited_only,
        products_only: saved.products_only,
        unread,
    })
}

pub(crate) fn list(db: &Database) -> Result<Vec<SavedSearchView>, String> {
    db.saved_searches()
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|saved| view(db, saved))
        .collect()
}

/// Nom affiché : sans espaces autour, ni vide ni trop long.
pub fn validate_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("donnez un nom à la recherche".to_owned());
    }
    if name.chars().count() > MAX_SAVED_NAME_CHARS {
        return Err("nom trop long".to_owned());
    }
    Ok(name.to_owned())
}

pub(crate) fn save(
    db: &Database,
    name: &str,
    search: Option<String>,
    scope: Scope,
    exploited_only: bool,
    products_only: bool,
    now: i64,
) -> Result<SavedSearchView, String> {
    let name = validate_name(name)?;
    let search = validate_search(search)?.unwrap_or_default();
    if search.is_empty() && !exploited_only && !products_only {
        return Err("rien à enregistrer : saisissez une recherche ou cochez un filtre".to_owned());
    }
    let mut saved = SavedSearch {
        id: 0,
        name,
        search,
        scope: scope.into(),
        exploited_only,
        products_only,
    };
    saved.id = db
        .save_search(&saved, now)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("{MAX_SAVED_SEARCHES} recherches enregistrées au plus"))?;
    view(db, saved)
}

#[tauri::command(async)]
pub fn saved_searches(db: State<'_, AppDb>) -> Result<Vec<SavedSearchView>, String> {
    list(&*read(&db)?)
}

#[tauri::command(async)]
pub fn save_search(
    db: State<'_, AppDb>,
    name: String,
    search: Option<String>,
    scope: Scope,
    exploited_only: bool,
    products_only: bool,
) -> Result<SavedSearchView, String> {
    save(
        &*lock(&db)?,
        &name,
        search,
        scope,
        exploited_only,
        products_only,
        now(),
    )
}

#[tauri::command(async)]
pub fn delete_saved_search(db: State<'_, AppDb>, id: i64) -> Result<bool, String> {
    lock(&db)?
        .delete_saved_search(id)
        .map_err(|e| e.to_string())
}
