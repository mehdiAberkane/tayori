//! Fenêtre principale : elle n'affiche que l'application elle-même. Aucune page
//! distante ne s'y charge, et aucune autre fenêtre ne peut être ouverte depuis
//! la page ; les liens partent dans le navigateur du système
//! (`commands::reader::open_article_link`).
//!
//! La fermer la détruit, pour libérer la mémoire du moteur web ; elle est
//! recréée à l'ouverture suivante, à la même place.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use tauri::webview::NewWindowResponse;
use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, Runtime, Url, WebviewWindow,
    WebviewWindowBuilder, Window, WindowEvent,
};

use crate::commands::{AppPending, AppScheduler};
use crate::reader::images::ArticleImages;
use crate::summary::Summarizer;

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
        WindowEvent::CloseRequested { .. } => remember(window),
        WindowEvent::Destroyed => release(window.app_handle()),
        _ => {}
    }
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

/// Place de la fenêtre, gardée tant que Tayori tourne.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    maximized: bool,
}

#[derive(Default)]
pub struct LastPlace(Mutex<Option<Place>>);

impl LastPlace {
    fn get(&self) -> Option<Place> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Agrandie, la fenêtre garde aussi la taille qu'elle avait avant.
    fn set(&self, place: Place) {
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *last = Some(match *last {
            Some(before) if place.maximized => Place {
                maximized: true,
                ..before
            },
            _ => place,
        });
    }
}

impl Place {
    /// `None` si la fenêtre est réduite : sa position ne veut alors rien dire.
    fn of<R: Runtime>(window: &Window<R>) -> Option<Self> {
        if window.is_minimized().unwrap_or(true) {
            return None;
        }
        Some(Self {
            position: window.outer_position().ok()?,
            size: window.inner_size().ok()?,
            maximized: window.is_maximized().ok()?,
        })
    }

    fn restore<R: Runtime>(self, window: &WebviewWindow<R>) {
        // Un écran débranché depuis : la fenêtre reste à sa place par défaut.
        let on_screen = window.available_monitors().is_ok_and(|monitors| {
            monitors
                .iter()
                .any(|m| self.starts_on(*m.position(), *m.size()))
        });
        if on_screen {
            let _ = window.set_position(self.position);
            let _ = window.set_size(self.size);
        }
        if self.maximized {
            let _ = window.maximize();
        }
    }

    /// Le haut de la fenêtre, par où on la déplace, est-il sur cet écran ?
    fn starts_on(self, screen: PhysicalPosition<i32>, size: PhysicalSize<u32>) -> bool {
        const MARGIN: i64 = 50;
        let inside = |at: i32, start: i32, length: u32| {
            let offset = i64::from(at) - i64::from(start);
            offset >= -MARGIN && offset + MARGIN < i64::from(length)
        };
        inside(self.position.x, screen.x, size.width)
            && inside(self.position.y, screen.y, size.height)
    }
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

    fn place(x: i32, y: i32, width: u32, maximized: bool) -> Place {
        Place {
            position: PhysicalPosition::new(x, y),
            size: PhysicalSize::new(width, 800),
            maximized,
        }
    }

    #[test]
    fn la_fenetre_ne_revient_que_sur_un_ecran_present() {
        let on = |x, y, left| {
            place(x, y, 1200, false).starts_on(
                PhysicalPosition::new(left, 0),
                PhysicalSize::new(1920, 1080),
            )
        };
        assert!(on(100, 100, 0));
        assert!(on(-8, 0, 0), "bords invisibles de Windows");
        assert!(on(-1800, 10, -1920), "écran de gauche");
        assert!(!on(-1800, 10, 0), "écran débranché");
        assert!(!on(1900, 10, 0));
        assert!(!on(100, 1070, 0));
        assert!(!on(i32::MIN, i32::MAX, 0));
    }

    #[test]
    fn une_fenetre_agrandie_garde_sa_taille_d_avant() {
        let last = LastPlace::default();
        last.set(place(10, 10, 900, false));
        last.set(place(-8, -8, 1936, true));
        assert_eq!(last.get(), Some(place(10, 10, 900, true)));
        last.set(place(20, 20, 1000, false));
        assert_eq!(last.get(), Some(place(20, 20, 1000, false)));
    }
}
