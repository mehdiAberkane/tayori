//! Apparence de la fenêtre.

use tauri::{Runtime, State, Theme, WebviewWindow};

use super::{AppDb, lock};
use crate::db::{Appearance, ThemeMode};

#[tauri::command]
pub fn get_appearance(db: State<'_, AppDb>) -> Result<Appearance, String> {
    lock(&db)?.appearance().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_appearance(
    db: State<'_, AppDb>,
    palette: &str,
    mode: ThemeMode,
    compact: bool,
) -> Result<Appearance, String> {
    let appearance = Appearance::new(palette, mode, compact);
    lock(&db)?
        .save_appearance(&appearance)
        .map_err(|e| e.to_string())?;
    Ok(appearance)
}

/// Accorde la barre de titre au thème affiché ; `None` : elle suit le système.
///
/// Passe par Rust pour ne pas ouvrir à la page les commandes de fenêtre de Tauri.
#[tauri::command]
pub fn set_title_bar<R: Runtime>(
    window: WebviewWindow<R>,
    theme: Option<Theme>,
) -> Result<(), String> {
    window.set_theme(theme).map_err(|e| e.to_string())
}
