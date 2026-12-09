//! Icône de la zone de notification : menu « Ouvrir », « Actualiser »,
//! « Quitter », et nombre de non lus dans l'info-bulle. Fermer la fenêtre la
//! masque : Tayori continue d'actualiser en arrière-plan.

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Runtime};

use crate::commands::{AppDb, AppScheduler};
use crate::refresh::lock;

const TRAY_ID: &str = "tayori";
const MENU_OPEN: &str = "open";
const MENU_REFRESH: &str = "refresh";
const MENU_QUIT: &str = "quit";

/// Texte de l'info-bulle selon le nombre de non lus.
pub fn tooltip(unread: u64) -> String {
    match unread {
        0 => "Tayori".to_owned(),
        1 => "Tayori — 1 non lu".to_owned(),
        n => format!("Tayori — {n} non lus"),
    }
}

/// Ramène la fenêtre principale au premier plan.
pub fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Met à jour le nombre de non lus de l'info-bulle.
pub fn update_unread<R: Runtime>(app: &AppHandle<R>) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let Some(db) = app.try_state::<AppDb>() else {
        return;
    };
    let total = lock(&db.0).unread_counts().map(|c| c.total).unwrap_or(0);
    let _ = tray.set_tooltip(Some(tooltip(total)));
}

/// Crée l'icône et son menu.
pub fn create<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, MENU_OPEN, "Ouvrir", true, None::<&str>)?,
            &MenuItem::with_id(app, MENU_REFRESH, "Actualiser", true, None::<&str>)?,
            &MenuItem::with_id(app, MENU_QUIT, "Quitter", true, None::<&str>)?,
        ],
    )?;
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip(tooltip(0))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            MENU_OPEN => show_main_window(app),
            MENU_REFRESH => {
                // Un passage automatique : il notifie les nouveaux articles.
                if let Some(scheduler) = app.try_state::<AppScheduler>() {
                    scheduler.0.refresh_now();
                }
            }
            MENU_QUIT => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    update_unread(app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn l_info_bulle_donne_le_nombre_de_non_lus() {
        assert_eq!(tooltip(0), "Tayori");
        assert_eq!(tooltip(1), "Tayori — 1 non lu");
        assert_eq!(tooltip(42), "Tayori — 42 non lus");
    }
}
