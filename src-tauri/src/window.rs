//! Fenêtre principale : elle n'affiche que l'application elle-même. Aucune page
//! distante ne s'y charge, et aucune autre fenêtre ne peut être ouverte depuis
//! la page ; les liens partent dans le navigateur du système
//! (`commands::reader::open_article_link`).
//!
//! La fermer la détruit, pour libérer la mémoire du moteur web ; elle est
//! recréée à l'ouverture suivante, à la même place, même après avoir quitté
//! Tayori (`place`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tauri::webview::NewWindowResponse;
use tauri::{
    AppHandle, Manager, Runtime, Url, WebviewWindow, WebviewWindowBuilder, Window, WindowEvent,
};

use crate::commands::{AppDb, AppPending, AppScheduler, lock};
use crate::reader::images::ArticleImages;
use crate::summary::Summarizer;

mod place;
pub use place::LastPlace;
use place::Place;

/// Nom de la seule fenêtre (`tauri.conf.json`).
const MAIN: &str = "main";

/// Adresse de l'application : `http://tauri.localhost` sous Windows (servie par
/// Tauri, jamais par le réseau), `tauri://localhost` ailleurs.
const APP_ORIGIN: (&str, &str) = if cfg!(windows) {
    ("http", "tauri.localhost")
} else {
    ("tauri", "localhost")
};

/// Vrai pour une adresse de l'application, ou du serveur de développement
/// (`dev_url`, donné seulement par `tauri dev`).
pub fn is_app_url(url: &Url, dev_url: Option<&Url>) -> bool {
    let is_app = url.scheme() == APP_ORIGIN.0
        && url.host_str() == Some(APP_ORIGIN.1)
        && url.port().is_none();
    is_app || dev_url.is_some_and(|dev| dev.origin().is_tuple() && dev.origin() == url.origin())
}

/// La fenêtre a été créée transparente.
static TRANSPARENT: AtomicBool = AtomicBool::new(false);

/// Transparente seulement là où « Verre » peut laisser voir le bureau (Windows 11) :
/// ailleurs, rien ne change.
pub fn transparent_wanted() -> bool {
    crate::commands::appearance::has_mica()
}

/// Vrai si la fenêtre ouverte a été créée transparente.
pub fn is_transparent() -> bool {
    TRANSPARENT.load(Ordering::SeqCst)
}

/// Crée la fenêtre décrite dans `tauri.conf.json` (`"create": false`), avec ses
/// gardes de navigation, là où elle était à sa dernière fermeture.
///
/// À appeler au démarrage ou par `show` : sous Windows, créer une fenêtre
/// depuis un gestionnaire d'événement bloque l'application.
pub fn create<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<WebviewWindow<R>> {
    let config = app
        .config()
        .app
        .windows
        .first()
        .ok_or(tauri::Error::WindowNotFound)?;
    let dev_url = tauri::is_dev()
        .then(|| app.config().build.dev_url.clone())
        .flatten();
    let transparent = transparent_wanted();
    let window = WebviewWindowBuilder::from_config(app, config)?
        .visible(false)
        .transparent(transparent)
        .on_navigation(move |url| is_app_url(url, dev_url.as_ref()))
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .build()?;
    TRANSPARENT.store(transparent, Ordering::SeqCst);
    if let Some(place) = app.try_state::<LastPlace>().and_then(|last| last.get()) {
        place.restore(&window);
    }
    focus(&window);
    Ok(window)
}

fn focus<R: Runtime>(window: &WebviewWindow<R>) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

/// Ramène la fenêtre au premier plan, ou la recrée si elle a été fermée.
pub fn show<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(MAIN) {
        focus(&window);
        return;
    }
    // Deux demandes de suite n'ouvrent qu'une fenêtre.
    static OPENING: Mutex<()> = Mutex::new(());
    let app = app.clone();
    std::thread::spawn(move || {
        let _one = OPENING.lock().unwrap_or_else(PoisonError::into_inner);
        match app.get_webview_window(MAIN) {
            Some(window) => focus(&window),
            None => {
                if let Err(e) = create(&app) {
                    eprintln!("fenêtre impossible à ouvrir : {e}");
                }
            }
        }
    });
}

/// Suit la fermeture de la fenêtre.
pub fn on_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if window.label() != MAIN {
        return;
    }
    match event {
        WindowEvent::CloseRequested { .. } => {
            remember(window);
            save_later(window.app_handle(), Duration::ZERO);
        }
        WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
            save_later(window.app_handle(), SETTLE);
        }
        WindowEvent::Destroyed => release(window.app_handle()),
        _ => {}
    }
}

/// Sans mouvement pendant ce temps, la fenêtre est posée. Lue pendant un
/// déplacement ou une animation, sa place serait fausse.
const SETTLE: Duration = Duration::from_millis(500);

/// Enregistre la place de la fenêtre une fois posée. Sans attendre la sortie :
/// sous Windows, une mise à jour ferme l'application sans prévenir.
fn save_later<R: Runtime>(app: &AppHandle<R>, wait: Duration) {
    let Some(last) = app.try_state::<LastPlace>() else {
        return;
    };
    // Une seule attente à la fois, que chaque mouvement prolonge.
    if !last.moved() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let last = app.state::<LastPlace>();
        loop {
            let seen = last.moves();
            tokio::time::sleep(wait).await;
            if last.settled(seen) {
                break;
            }
        }
        if let Some(window) = app.get_webview_window(MAIN) {
            remember(&window.as_ref().window());
        }
        save(&app);
    });
}

/// Écrit la place retenue en base, si elle a changé.
fn save<R: Runtime>(app: &AppHandle<R>) {
    let (Some(last), Some(db)) = (app.try_state::<LastPlace>(), app.try_state::<AppDb>()) else {
        return;
    };
    if let Some(place) = last.to_save()
        && let Ok(db) = lock(&db)
        && let Err(e) = db.save_window_place(&place.to_text())
    {
        eprintln!("place de la fenêtre non enregistrée : {e}");
    }
}

/// À la sortie : une fenêtre déplacée juste avant n'a pas eu le temps d'être
/// enregistrée.
pub fn on_exit<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(MAIN) {
        remember(&window.as_ref().window());
    }
    save(app);
}

/// Retient la place de la fenêtre, pour l'y recréer.
pub fn remember<R: Runtime>(window: &Window<R>) {
    if let (Some(place), Some(last)) = (Place::of(window), window.try_state::<LastPlace>()) {
        last.set(place);
    }
}

/// Oublie ce qui ne servait qu'à la fenêtre : import en attente, images de
/// l'article ouvert, résumé en cours (son résultat n'irait nulle part).
pub fn release<R: Runtime>(app: &AppHandle<R>) {
    crate::commands::transfer::cancel_pending(app.state::<AppPending>());
    app.state::<ArticleImages>().close();
    app.state::<Summarizer>().cancel();
    app.state::<AppScheduler>().0.forget_online();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    fn app_url() -> String {
        format!("{}://{}", APP_ORIGIN.0, APP_ORIGIN.1)
    }

    #[test]
    fn la_fenetre_ne_navigue_que_dans_l_application() {
        let app = app_url();
        for ok in [format!("{app}/"), format!("{app}/index.html#x")] {
            assert!(is_app_url(&url(&ok), None), "{ok}");
        }
        for refused in [
            "https://evil.fr/".to_owned(),
            "https://localhost/".to_owned(),
            "http://localhost:1420/".to_owned(),
            "http://tauri.localhost.evil.fr/".to_owned(),
            "http://tauri.localhost:8080/".to_owned(),
            "https://tauri.localhost@evil.fr/".to_owned(),
            "data:text/html,<script>alert(1)</script>".to_owned(),
            "javascript:alert(1)".to_owned(),
            "file:///etc/passwd".to_owned(),
            "about:blank".to_owned(),
            format!("{app}.evil.fr/"),
        ] {
            assert!(!is_app_url(&url(&refused), None), "{refused}");
        }
    }

    #[test]
    fn le_serveur_de_developpement_n_est_accepte_que_sur_son_origine() {
        let dev = url("http://localhost:1420");
        assert!(is_app_url(&url("http://localhost:1420/src/x"), Some(&dev)));
        assert!(!is_app_url(&url("http://localhost:3000/"), Some(&dev)));
        assert!(!is_app_url(&url("https://evil.fr/"), Some(&dev)));
    }

    /// La fenêtre ne passe que par `create`, et n'a que les droits qui servent.
    #[test]
    fn la_configuration_ne_contourne_pas_les_gardes() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let windows = conf["app"]["windows"].as_array().unwrap();
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0]["create"], false);
        assert_eq!(windows[0]["label"], MAIN);

        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        assert!(capability.get("remote").is_none());
        let not_ours: Vec<_> = capability["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_str().unwrap())
            .filter(|p| !p.starts_with("allow-"))
            .collect();
        assert_eq!(
            not_ours,
            ["core:event:allow-listen", "core:event:allow-unlisten"]
        );
    }
}
