//! Apparence de la fenêtre.

use tauri::window::{Color, Effect, EffectsBuilder};
use tauri::{AppHandle, Runtime, State, Theme, WebviewWindow};

use super::transfer::pick_file;
use super::{AppDb, lock};
use crate::background;
use crate::db::{Appearance, ThemeMode};

#[tauri::command(async)]
pub fn get_appearance(db: State<'_, AppDb>) -> Result<Appearance, String> {
    lock(&db)?.appearance().map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn set_appearance(
    db: State<'_, AppDb>,
    palette: &str,
    mode: ThemeMode,
    compact: bool,
    image_strength: u8,
) -> Result<Appearance, String> {
    let appearance = Appearance::new(palette, mode, compact, image_strength);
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

/// Vrai si le système sait dessiner le bureau, flouté, derrière la fenêtre
/// (effet Mica : Windows 11, à partir de la version 22000). La fenêtre est
/// alors créée transparente (`window::create`) : l'effet l'exige.
#[cfg(windows)]
pub fn has_mica() -> bool {
    windows_version::OsVersion::current().build >= 22_000
}

#[cfg(not(windows))]
pub fn has_mica() -> bool {
    false
}

/// L'effet n'est posé que sur une fenêtre transparente : sur une fenêtre
/// opaque, Windows peint en noir ce que le bureau devait remplir (TAY-74).
pub fn glass_allowed(mica: bool, transparent: bool) -> bool {
    mica && transparent
}

/// Laisse voir le bureau derrière la fenêtre, ou la rend opaque. Rend vrai si
/// l'effet est en place ; sinon, le thème garde son propre décor.
///
/// Passe par Rust, comme `set_title_bar`. Sous macOS, il faudrait l'interface
/// privée d'Apple : l'effet n'y est pas proposé.
#[tauri::command]
pub fn set_glass<R: Runtime>(window: WebviewWindow<R>, shown: bool) -> Result<bool, String> {
    if !glass_allowed(has_mica(), crate::window::is_transparent()) {
        return Ok(false);
    }
    let (effects, color) = if shown {
        let mica = EffectsBuilder::new().effect(Effect::Mica).build();
        (Some(mica), Some(Color(0, 0, 0, 0)))
    } else {
        (None, None)
    };
    window.set_effects(effects).map_err(|e| e.to_string())?;
    // Fenêtre transparente : la page, opaque hors de « Verre », couvre le bureau.
    window
        .set_background_color(color)
        .map_err(|e| e.to_string())?;
    Ok(shown)
}

#[tauri::command(async)]
pub fn get_background(db: State<'_, AppDb>) -> Result<Option<String>, String> {
    lock(&db)?.background().map_err(|e| e.to_string())
}

/// Choisit une image et la rend à la fenêtre, qui la réduit ; rien n'est encore
/// enregistré. `None` si la fenêtre du système est annulée.
#[tauri::command]
pub async fn pick_background<R: Runtime>(app: AppHandle<R>) -> Result<Option<String>, String> {
    let Some(path) = pick_file(&app, "Images", &background::EXTENSIONS).await else {
        return Ok(None);
    };
    tauri::async_runtime::spawn_blocking(move || background::read_image(&path))
        .await
        .map_err(|e| e.to_string())?
        .map(Some)
}

/// Garde l'image réduite par la fenêtre ; `None` l'enlève.
#[tauri::command(async)]
pub fn set_background(db: State<'_, AppDb>, image: Option<&str>) -> Result<(), String> {
    if let Some(image) = image {
        background::check_kept(image)?;
    }
    lock(&db)?.save_background(image).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_verre_ne_peint_jamais_une_fenetre_opaque() {
        // Le cas du bug : Mica sur une fenêtre opaque donnait une fenêtre noire.
        assert!(!glass_allowed(true, false));
        assert!(!glass_allowed(false, true));
        assert!(!glass_allowed(false, false));
        assert!(glass_allowed(true, true));
        // La fenêtre n'est transparente que là où l'effet est proposé.
        assert_eq!(crate::window::transparent_wanted(), has_mica());
    }
}
