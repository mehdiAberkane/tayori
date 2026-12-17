//! Import, export et sauvegarde. Les fichiers sont choisis par des fenêtres du
//! système ouvertes côté Rust.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use tauri::{AppHandle, Runtime, State};
use tauri_plugin_dialog::DialogExt;

use super::{AppDb, AppNet, AppScheduler, lock, now};
use crate::transfer::{
    self, ImportPreview, ImportResult, MAX_BACKUP_BYTES, RestorePreview, RestoreResult,
    opml::MAX_OPML_BYTES,
};

/// Import en attente de confirmation : le fichier lu par Rust reste ici, la
/// fenêtre ne voit que l'aperçu et ne renvoie jamais le contenu.
#[derive(Default)]
pub struct AppPending(pub Mutex<Option<Pending>>);

pub enum Pending {
    Opml(Vec<transfer::opml::OpmlFeed>),
    Backup(Box<transfer::Backup>),
}

fn pending_slot(p: &AppPending) -> MutexGuard<'_, Option<Pending>> {
    p.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Fenêtre « Ouvrir » du système, ouverte par Rust ; `None` si annulée.
pub(super) async fn pick_file<R: Runtime>(
    app: &AppHandle<R>,
    label: &str,
    extensions: &[&str],
) -> Option<std::path::PathBuf> {
    let dialog = app.dialog().file().add_filter(label, extensions);
    tauri::async_runtime::spawn_blocking(move || dialog.blocking_pick_file())
        .await
        .ok()
        .flatten()
        .and_then(|p| p.into_path().ok())
}

/// Fenêtre « Enregistrer » du système, ouverte par Rust ; `None` si annulée.
pub(super) async fn save_file<R: Runtime>(
    app: &AppHandle<R>,
    name: &str,
    label: &str,
    extensions: &[&str],
) -> Option<std::path::PathBuf> {
    let dialog = app
        .dialog()
        .file()
        .set_file_name(name)
        .add_filter(label, extensions);
    tauri::async_runtime::spawn_blocking(move || dialog.blocking_save_file())
        .await
        .ok()
        .flatten()
        .and_then(|p| p.into_path().ok())
}

pub(super) fn write_file(path: &std::path::Path, content: &str) -> Result<(), String> {
    std::fs::write(path, content).map_err(|e| format!("écriture impossible : {e}"))
}

/// Choisit un fichier OPML et en montre l'aperçu ; rien n'est importé.
#[tauri::command]
pub async fn pick_opml<R: Runtime>(
    app: AppHandle<R>,
    db: State<'_, AppDb>,
    pending: State<'_, AppPending>,
) -> Result<Option<ImportPreview>, String> {
    let Some(path) = pick_file(&app, "OPML", &["opml", "xml"]).await else {
        return Ok(None);
    };
    stage_opml(&path, &db, &pending).map(Some)
}

/// Lit l'OPML et le met en attente de confirmation.
pub(crate) fn stage_opml(
    path: &Path,
    db: &AppDb,
    pending: &AppPending,
) -> Result<ImportPreview, String> {
    let bytes = transfer::read_capped(path, MAX_OPML_BYTES)?;
    let feeds = transfer::opml::parse_opml(&bytes).map_err(|e| e.to_string())?;
    let preview = {
        let db = lock(db)?;
        transfer::preview_import(&db, &feeds)?
    };
    *pending_slot(pending) = Some(Pending::Opml(feeds));
    Ok(preview)
}

/// Importe l'OPML dont l'aperçu a été montré. Hors du fil de la fenêtre, pour ne
/// pas la geler ; de même pour la restauration.
#[tauri::command(async)]
pub fn confirm_opml_import(
    db: State<'_, AppDb>,
    pending: State<'_, AppPending>,
    scheduler: State<'_, AppScheduler>,
) -> Result<ImportResult, String> {
    let Some(Pending::Opml(feeds)) = pending_slot(&pending).take() else {
        return Err("aucun import en attente".to_owned());
    };
    let result = {
        let mut db = lock(&db)?;
        transfer::apply_import(&mut db, &feeds, now())?
    };
    // Les nouvelles sources sont lues tout de suite.
    scheduler.0.wake();
    Ok(result)
}

/// Abandonne l'import ou la restauration en attente.
#[tauri::command]
pub fn cancel_pending(pending: State<'_, AppPending>) {
    *pending_slot(&pending) = None;
}

/// Exporte les sources en OPML dans un fichier choisi ; `false` si annulé.
#[tauri::command]
pub async fn export_opml<R: Runtime>(
    app: AppHandle<R>,
    db: State<'_, AppDb>,
) -> Result<bool, String> {
    let content = {
        let db = lock(&db)?;
        transfer::export_opml(&db)?
    };
    let Some(path) = save_file(&app, "tayori.opml", "OPML", &["opml"]).await else {
        return Ok(false);
    };
    write_file(&path, &content)?;
    Ok(true)
}

/// Sauvegarde complète dans un fichier choisi ; `None` si annulé, sinon le nombre
/// d'articles gardés écrits sans leur contenu, faute de place.
#[tauri::command]
pub async fn export_backup<R: Runtime>(
    app: AppHandle<R>,
    db: State<'_, AppDb>,
) -> Result<Option<usize>, String> {
    let backup = {
        let db = lock(&db)?;
        transfer::build_backup(&db, now())?
    };
    let content = serde_json::to_string_pretty(&backup).map_err(|e| e.to_string())?;
    let Some(path) = save_file(
        &app,
        "tayori-sauvegarde.json",
        "Sauvegarde Tayori",
        &["json"],
    )
    .await
    else {
        return Ok(None);
    };
    write_file(&path, &content)?;
    Ok(Some(backup.contents_left_out))
}

/// Choisit une sauvegarde et en montre l'aperçu ; rien n'est restauré.
#[tauri::command]
pub async fn pick_backup<R: Runtime>(
    app: AppHandle<R>,
    db: State<'_, AppDb>,
    pending: State<'_, AppPending>,
) -> Result<Option<RestorePreview>, String> {
    let Some(path) = pick_file(&app, "Sauvegarde Tayori", &["json"]).await else {
        return Ok(None);
    };
    stage_backup(&path, &db, &pending).map(Some)
}

/// Lit la sauvegarde et la met en attente de confirmation.
pub(crate) fn stage_backup(
    path: &Path,
    db: &AppDb,
    pending: &AppPending,
) -> Result<RestorePreview, String> {
    let bytes = transfer::read_capped(path, MAX_BACKUP_BYTES)?;
    let backup = transfer::parse_backup(&bytes)?;
    let preview = {
        let db = lock(db)?;
        transfer::preview_restore(&db, &backup)?
    };
    *pending_slot(pending) = Some(Pending::Backup(Box::new(backup)));
    Ok(preview)
}

/// Restaure la sauvegarde dont l'aperçu a été montré (fusion, rien n'est supprimé).
#[tauri::command(async)]
pub fn confirm_restore(
    db: State<'_, AppDb>,
    net: State<'_, AppNet>,
    pending: State<'_, AppPending>,
    scheduler: State<'_, AppScheduler>,
) -> Result<RestoreResult, String> {
    let Some(Pending::Backup(backup)) = pending_slot(&pending).take() else {
        return Err("aucune restauration en attente".to_owned());
    };
    let result = {
        let mut db = lock(&db)?;
        let result = transfer::apply_restore(&mut db, &backup, now())?;
        let settings = db.settings().map_err(|e| e.to_string())?;
        net.0.set_generic_user_agent(settings.generic_user_agent);
        result
    };
    scheduler.0.wake();
    Ok(result)
}
