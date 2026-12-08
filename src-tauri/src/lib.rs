pub mod commands;
pub mod db;
pub mod feeds;
pub mod net;
pub mod refresh;

use std::sync::Mutex;

use commands::{AppDb, AppNet};
use serde::Serialize;
use tauri::Manager;

/// Informations affichées dans la fenêtre (nom, version).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppInfo {
    pub name: String,
    pub version: String,
}

/// Construit les informations de l'application à partir du paquet Cargo,
/// seule source du numéro de version côté Rust.
pub fn app_info() -> AppInfo {
    AppInfo {
        name: "Tayori".to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
    }
}

#[tauri::command]
fn get_app_info() -> AppInfo {
    app_info()
}

pub fn run() {
    tauri::Builder::default()
        // Ouverture des liens depuis Rust seulement : aucune permission opener
        // n'est donnée à la fenêtre (voir commands::open_article).
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let path = app.path().app_data_dir()?.join(db::DB_FILE_NAME);
            let database = db::Database::open(&path)?;
            app.manage(AppDb(Mutex::new(database)));
            app.manage(AppNet(net::Fetcher::new()?));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_app_info,
            commands::discover_feeds,
            commands::add_source,
            commands::list_sources,
            commands::rename_source,
            commands::delete_source,
            commands::refresh_all_sources,
            commands::refresh_source,
            commands::list_articles,
            commands::unread_counts,
            commands::set_article_read,
            commands::mark_all_read,
            commands::open_article,
            commands::list_categories,
            commands::create_category,
            commands::rename_category,
            commands::set_category_color,
            commands::delete_category,
            commands::set_source_category,
        ])
        .run(tauri::generate_context!())
        .expect("erreur au lancement de Tayori");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_info_porte_le_nom_et_la_version_du_paquet() {
        let info = app_info();
        assert_eq!(info.name, "Tayori");
        assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
    }
}
