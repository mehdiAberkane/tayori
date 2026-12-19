//! Actualisation demandée par l'utilisateur.

use tauri::{AppHandle, Runtime, State};

use super::{AppDb, AppNet, AppScheduler, now};
use crate::refresh::{self, RefreshReport, SourceReport};

/// Actualise toutes les sources ; une source en erreur n'arrête pas les autres.
#[tauri::command]
pub async fn refresh_all_sources<R: Runtime>(
    app: AppHandle<R>,
    db: State<'_, AppDb>,
    net: State<'_, AppNet>,
    scheduler: State<'_, AppScheduler>,
) -> Result<RefreshReport, String> {
    let fetcher = net.0.clone();
    let _pass = scheduler.0.lock_pass().await;
    refresh::allow_manual_refresh(&db.0, None);
    let report = refresh::refresh_all(&fetcher, &db.0, now()).await;
    crate::tray::update_unread(&app);
    report
}

/// Actualise une seule source.
#[tauri::command]
pub async fn refresh_source<R: Runtime>(
    app: AppHandle<R>,
    db: State<'_, AppDb>,
    net: State<'_, AppNet>,
    scheduler: State<'_, AppScheduler>,
    id: i64,
) -> Result<SourceReport, String> {
    let fetcher = net.0.clone();
    let _pass = scheduler.0.lock_pass().await;
    refresh::refresh_exploited(&fetcher, &db.0, now()).await;
    refresh::allow_manual_refresh(&db.0, Some(id));
    let report = refresh::refresh_source(&fetcher, &db.0, id, now()).await;
    crate::tray::update_unread(&app);
    Ok(report)
}

/// La fenêtre signale si le PC est en ligne ; rien ne part hors ligne.
#[tauri::command]
pub fn set_online(scheduler: State<'_, AppScheduler>, online: bool) {
    scheduler.0.set_online(online);
}
