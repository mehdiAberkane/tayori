//! Mises à jour intégrées (plugin updater de Tauri), pilotées depuis Rust.
//!
//! La fenêtre n'a aucune permission `updater:*` ni `process:*` : elle demande
//! seulement « y a-t-il une version ? » et « installe-la ». L'adresse
//! (`plugins.updater.endpoints`, HTTPS sur la forge) et la clé publique qui
//! vérifie la signature (`plugins.updater.pubkey`) sont fixées dans
//! `tauri.conf.json` ; la clé privée ne vit que dans les secrets de la CI.

use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Runtime, State};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::commands::AppDb;
use crate::refresh::lock;

/// Notes de version affichées, au plus.
pub const MAX_NOTES_CHARS: usize = 20_000;

/// Mise à jour trouvée, gardée côté Rust jusqu'à son installation.
#[derive(Default)]
pub struct AppUpdate(pub Mutex<Option<Update>>);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub current_version: String,
    /// Notes de version en texte brut : affichées comme du texte, jamais du HTML.
    pub notes: String,
}

/// Notes de version en texte brut : fins de ligne unifiées, caractères de
/// contrôle retirés (sauf retour à la ligne et tabulation), longueur bornée.
pub fn release_notes(body: Option<&str>) -> String {
    let text = body.unwrap_or_default().replace("\r\n", "\n");
    let mut out: String = text
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .filter(|c| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .take(MAX_NOTES_CHARS)
        .collect();
    let trimmed = out.trim_end().len();
    out.truncate(trimmed);
    out.trim_start_matches('\n').to_owned()
}

fn info(update: &Update) -> UpdateInfo {
    UpdateInfo {
        version: update.version.clone(),
        current_version: update.current_version.clone(),
        notes: release_notes(update.body.as_deref()),
    }
}

fn slot<'a>(state: &'a State<'_, AppUpdate>) -> std::sync::MutexGuard<'a, Option<Update>> {
    state.0.lock().unwrap_or_else(|p| p.into_inner())
}

/// Cherche une nouvelle version ; `None` si l'application est à jour.
#[tauri::command]
pub async fn check_update<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppUpdate>,
) -> Result<Option<UpdateInfo>, String> {
    let update = app
        .updater()
        .map_err(|e| format!("mise à jour impossible : {e}"))?
        .check()
        .await
        .map_err(|e| format!("impossible de chercher une mise à jour : {e}"))?;
    let found = update.as_ref().map(info);
    *slot(&state) = update;
    Ok(found)
}

/// Télécharge, vérifie la signature, installe la version trouvée puis relance
/// l'application. Une signature fausse arrête tout avant l'installation.
#[tauri::command]
pub async fn install_update<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppUpdate>,
    db: State<'_, AppDb>,
) -> Result<(), String> {
    let Some(update) = slot(&state).take() else {
        return Err("aucune mise à jour en attente".to_owned());
    };
    // Noté avant : sous Windows, l'installation ferme l'application elle-même.
    let reopen = |open| lock(&db.0).set_window_after_update(open);
    let _ = reopen(true);
    if let Err(e) = update.download_and_install(|_, _| {}, || {}).await {
        let _ = reopen(false);
        return Err(format!("mise à jour refusée : {e}"));
    }
    app.restart()
}

#[cfg(test)]
mod tests;
