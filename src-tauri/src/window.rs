//! Fenêtre principale : elle n'affiche que l'application elle-même. Aucune page
//! distante ne s'y charge, et aucune autre fenêtre ne peut être ouverte depuis
//! la page ; les liens partent dans le navigateur du système
//! (`commands::reader::open_article_link`).

use tauri::webview::NewWindowResponse;
use tauri::{App, Runtime, Url, WebviewWindow, WebviewWindowBuilder};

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

/// Crée la fenêtre décrite dans `tauri.conf.json` (`"create": false`), avec ses
/// gardes de navigation.
pub fn create<R: Runtime>(app: &App<R>) -> tauri::Result<WebviewWindow<R>> {
    let config = app
        .config()
        .app
        .windows
        .first()
        .ok_or(tauri::Error::WindowNotFound)?;
    let dev_url = tauri::is_dev()
        .then(|| app.config().build.dev_url.clone())
        .flatten();
    WebviewWindowBuilder::from_config(app.handle(), config)?
        .on_navigation(move |url| is_app_url(url, dev_url.as_ref()))
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .build()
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
