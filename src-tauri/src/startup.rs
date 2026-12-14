//! Lancement avec la session : Tayori démarre dans la zone de notification,
//! sans ouvrir sa fenêtre.

use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_autostart::ManagerExt;

use crate::commands::AppDb;
use crate::refresh::lock;

/// Argument ajouté par le lancement automatique.
pub const MINIMIZED_ARG: &str = "--minimized";

pub fn is_minimized(args: impl IntoIterator<Item = String>) -> bool {
    args.into_iter().any(|arg| arg == MINIMIZED_ARG)
}

/// Faut-il ouvrir la fenêtre à ce démarrage ? Oui aussi après une mise à jour
/// demandée dans la fenêtre : l'application est alors relancée avec ses arguments
/// d'origine.
pub fn opens_window<R: Runtime>(app: &AppHandle<R>, minimized: bool) -> bool {
    let after_update = lock(&app.state::<AppDb>().0)
        .take_window_after_update()
        .unwrap_or(false);
    after_update || !minimized
}

/// Un lancement automatique activé avant cette version n'a pas l'argument : il
/// est réécrit une fois. Coupé par l'utilisateur, il le reste.
pub fn upgrade_autostart<R: Runtime>(app: &AppHandle<R>) {
    // En développement, ce serait la version de travail qui serait lancée.
    if tauri::is_dev() {
        return;
    }
    let db = app.state::<AppDb>();
    if lock(&db.0).autostart_upgraded().unwrap_or(true) {
        return;
    }
    let launcher = app.autolaunch();
    let done = match launcher.is_enabled() {
        Ok(true) => launcher.enable().is_ok(),
        Ok(false) => true,
        Err(_) => false,
    };
    // Un échec sera retenté au prochain démarrage.
    if done {
        let _ = lock(&db.0).set_autostart_upgraded();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seul_l_argument_exact_demarre_sans_fenetre() {
        let args = |list: &[&str]| is_minimized(list.iter().map(|a| (*a).to_owned()));
        assert!(args(&["tayori.exe", "--minimized"]));
        assert!(!args(&["tayori.exe"]));
        assert!(!args(&["tayori.exe", "--minimized=non", "minimized"]));
    }
}
