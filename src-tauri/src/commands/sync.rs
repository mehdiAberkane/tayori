//! Synchronisation entre ordinateurs : dossier choisi par une fenêtre du système
//! ouverte côté Rust, aperçu, puis accord.

use std::path::Path;
use std::sync::PoisonError;

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime, State};
use tauri_plugin_dialog::DialogExt;

use super::{AppDb, lock, now, read};
use crate::db::{Database, SyncKey};
use crate::sync::service::{self, AppSync};
use crate::sync::{self, SyncPreview};

/// Copie de la base faite avant la première fusion.
const COPY_NAME: &str = "tayori-avant-synchronisation.db";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncComputer {
    pub name: String,
    pub written_at: Option<i64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    /// `None` : synchronisation arrêtée.
    pub folder: Option<String>,
    /// Nom de cet ordinateur.
    pub computer: String,
    pub last_at: Option<i64>,
    pub last_error: Option<String>,
    pub computers: Vec<SyncComputer>,
}

fn status_of(db: &Database, computer: &str) -> Result<SyncStatus, String> {
    let get = |key| db.sync_get(key).map_err(|e| e.to_string());
    Ok(SyncStatus {
        folder: get(SyncKey::Folder)?,
        computer: computer.to_owned(),
        last_at: get(SyncKey::LastAt)?.and_then(|v| v.parse().ok()),
        last_error: get(SyncKey::LastError)?,
        computers: db
            .sync_peers()
            .map_err(|e| e.to_string())?
            .into_iter()
            // Le second fichier d'un ordinateur n'est montré que s'il pose problème.
            .filter(|p| p.error.is_some() || !sync::is_contents_file(&p.file))
            .map(|p| SyncComputer {
                name: p.name,
                written_at: p.written_at,
                error: p.error,
            })
            .collect(),
    })
}

#[tauri::command(async)]
pub fn sync_status(db: State<'_, AppDb>, state: State<'_, AppSync>) -> Result<SyncStatus, String> {
    status_of(&*read(&db)?, &state.computer)
}

/// Choisit un dossier et montre ce que donnerait la fusion ; `None` si annulé.
#[tauri::command]
pub async fn pick_sync_folder<R: Runtime>(
    app: AppHandle<R>,
) -> Result<Option<SyncPreview>, String> {
    let dialog = app.dialog().file();
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = dialog
            .blocking_pick_folder()
            .and_then(|p| p.into_path().ok())
        else {
            return Ok(None);
        };
        stage_folder(&path, &app.state::<AppDb>(), &app.state::<AppSync>()).map(Some)
    })
    .await
    .map_err(|_| "lecture du dossier interrompue".to_owned())?
}

/// Lit le dossier et le met en attente de confirmation.
pub(crate) fn stage_folder(
    path: &Path,
    db: &AppDb,
    state: &AppSync,
) -> Result<SyncPreview, String> {
    let preview = sync::preview(&db.0, path, now().saturating_mul(1000))?;
    *state.pending.lock().unwrap_or_else(PoisonError::into_inner) = Some(path.to_owned());
    Ok(preview)
}

/// Active la synchronisation avec le dossier dont l'aperçu a été montré, après
/// une copie de la base.
#[tauri::command(async)]
pub fn confirm_sync<R: Runtime>(
    app: AppHandle<R>,
    db: State<'_, AppDb>,
    state: State<'_, AppSync>,
) -> Result<SyncStatus, String> {
    let folder = state
        .pending
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .ok_or("aucun dossier choisi")?;
    let data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    copy_database(&db, &data)?;
    {
        let _one = state.alone();
        sync::enable(&db.0, &folder)?;
    }
    // Son échec est montré avec l'état, et le passage suivant réessaie.
    let _ = service::run(&app, true);
    status_of(&*lock(&db)?, &state.computer)
}

/// Copie la base dans `dir`, à la place de la copie précédente.
pub(crate) fn copy_database(db: &AppDb, dir: &Path) -> Result<(), String> {
    let failed = |e: String| format!("copie de la base impossible, rien n'a été changé : {e}");
    std::fs::create_dir_all(dir).map_err(|e| failed(e.to_string()))?;
    let temporary = dir.join(format!("{COPY_NAME}.tmp"));
    let _ = std::fs::remove_file(&temporary);
    lock(db)?
        .copy_to(&temporary)
        .map_err(|e| failed(e.to_string()))?;
    std::fs::rename(&temporary, dir.join(COPY_NAME)).map_err(|e| failed(e.to_string()))
}

/// Synchronise tout de suite.
#[tauri::command]
pub async fn sync_now<R: Runtime>(app: AppHandle<R>) -> Result<SyncStatus, String> {
    // L'erreur est dans l'état.
    let _ = service::run_in_background(&app).await;
    let (db, state) = (app.state::<AppDb>(), app.state::<AppSync>());
    let db = lock(&db)?;
    status_of(&db, &state.computer)
}

/// Arrête la synchronisation ; rien n'est supprimé, ni ici ni dans le dossier.
#[tauri::command(async)]
pub fn stop_sync(db: State<'_, AppDb>, state: State<'_, AppSync>) -> Result<SyncStatus, String> {
    let _one = state.alone();
    sync::disable(&db.0)?;
    status_of(&*lock(&db)?, &state.computer)
}
