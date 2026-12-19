//! Mots-clés, notifications, lancement au démarrage.

use tauri::{AppHandle, Runtime, State};

use super::{AppDb, lock};
use crate::alerts::keywords::{self, Keyword, KeywordMode, MAX_KEYWORDS};

#[tauri::command(async)]
pub fn list_keywords(db: State<'_, AppDb>) -> Result<Vec<Keyword>, String> {
    lock(&db)?.list_keywords().map_err(|e| e.to_string())
}

/// Ajoute un mot-clé suivi (`watch`) ou masqué (`mute`).
#[tauri::command(async)]
pub fn add_keyword(
    db: State<'_, AppDb>,
    word: String,
    mode: KeywordMode,
    whole_word: bool,
    notify: bool,
) -> Result<Vec<Keyword>, String> {
    let word = keywords::validate_word(&word)?;
    let db = lock(&db)?;
    if db.count_keywords().map_err(|e| e.to_string())? >= MAX_KEYWORDS {
        return Err(format!("{MAX_KEYWORDS} mots-clés au plus"));
    }
    db.insert_keyword(&word, mode, whole_word, notify)
        .map_err(|e| e.to_string())?;
    db.list_keywords().map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn delete_keyword(db: State<'_, AppDb>, id: i64) -> Result<Vec<Keyword>, String> {
    let db = lock(&db)?;
    db.delete_keyword(id).map_err(|e| e.to_string())?;
    db.list_keywords().map_err(|e| e.to_string())
}

/// Notifications des nouveaux articles d'une source (coupées par défaut).
#[tauri::command(async)]
pub fn set_source_notify(db: State<'_, AppDb>, id: i64, notify: bool) -> Result<bool, String> {
    lock(&db)?
        .set_source_notify(id, notify)
        .map_err(|e| e.to_string())
}

/// Notifications des nouveaux articles des sources d'une catégorie.
#[tauri::command(async)]
pub fn set_category_notify(db: State<'_, AppDb>, id: i64, notify: bool) -> Result<bool, String> {
    lock(&db)?
        .set_category_notify(id, notify)
        .map_err(|e| e.to_string())
}

/// Tayori est-il lancé au démarrage de la session ?
#[tauri::command]
pub fn get_autostart<R: Runtime>(app: AppHandle<R>) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

/// Lance (ou non) Tayori au démarrage de la session.
#[tauri::command]
pub fn set_autostart<R: Runtime>(app: AppHandle<R>, enabled: bool) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;
    let launcher = app.autolaunch();
    if enabled {
        launcher.enable()
    } else {
        launcher.disable()
    }
    .map_err(|e| e.to_string())?;
    launcher.is_enabled().map_err(|e| e.to_string())
}
