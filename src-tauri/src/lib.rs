pub mod alerts;
pub mod commands;
pub mod db;
pub mod feeds;
pub mod html;
pub mod kinds;
pub mod net;
pub mod products;
pub mod reader;
pub mod refresh;
pub mod summary;
pub mod transfer;
pub mod tray;
pub mod update;
pub mod window;

use std::sync::{Arc, Mutex};

use commands::{AppDb, AppNet, AppScheduler};
use refresh::scheduler::{self, RefreshEvent, Scheduler};
use serde::Serialize;
use tauri::{Emitter, Manager, WindowEvent};
use tauri_plugin_notification::NotificationExt;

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
        // Instance unique (en premier) : relancer Tayori ramène la fenêtre
        // déjà ouverte au lieu d'en ouvrir une seconde.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_main_window(app);
        }))
        // Notifications, lancement au démarrage : utilisés depuis Rust
        // seulement, aucune permission notification ni autostart pour la fenêtre.
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        // Ouverture des liens depuis Rust seulement : aucune permission opener
        // n'est donnée à la fenêtre (voir commands::open_article).
        .plugin(tauri_plugin_opener::init())
        // Fenêtres « Ouvrir » / « Enregistrer » ouvertes depuis Rust seulement :
        // aucune permission dialog ni fs n'est donnée à la fenêtre.
        .plugin(tauri_plugin_dialog::init())
        // Mises à jour : vérifiées et installées depuis Rust (src/update), aucune
        // permission updater ni process pour la fenêtre.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let path = app.path().app_data_dir()?.join(db::DB_FILE_NAME);
            let database = db::Database::open(&path)?;
            let fetcher = net::Fetcher::new()?;
            fetcher.set_generic_user_agent(database.settings()?.generic_user_agent);
            app.manage(AppDb(Mutex::new(database)));
            app.manage(AppNet(fetcher.clone()));
            let scheduler = Arc::new(Scheduler::default());
            app.manage(AppScheduler(Arc::clone(&scheduler)));
            app.manage(reader::images::ArticleImages::default());
            app.manage(commands::AppPending::default());
            app.manage(update::AppUpdate::default());
            app.manage(summary::Summarizer::new()?);

            // Après les états ci-dessus : la page appelle les commandes dès son chargement.
            window::create(app)?;
            tray::create(app.handle())?;

            // Actualisation en arrière-plan : au lancement, puis selon les
            // intervalles. La fenêtre reçoit un événement « refresh » ; les
            // nouveaux articles d'un passage donnent au plus une notification.
            let handle = app.handle().clone();
            let watcher = alerts::Watcher::default();
            tauri::async_runtime::spawn(async move {
                let db = handle.state::<AppDb>();
                let emit = |event: RefreshEvent| {
                    match &event {
                        RefreshEvent::Started { .. } => watcher.start(&db.0),
                        RefreshEvent::Finished { .. } => {
                            if let Some(notice) = watcher.finish(&db.0) {
                                let _ = handle
                                    .notification()
                                    .builder()
                                    .title(notice.title)
                                    .body(notice.body)
                                    .show();
                            }
                            tray::update_unread(&handle);
                        }
                    }
                    let _ = handle.emit("refresh", event);
                };
                scheduler::run_forever(&scheduler, &fetcher, &db.0, commands::now, &emit).await;
            });
            Ok(())
        })
        // Fermer la fenêtre la masque : Tayori reste dans la zone de
        // notification et continue d'actualiser (« Quitter » dans son menu).
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_app_info,
            commands::discover_feeds,
            commands::preview_page,
            commands::add_source,
            commands::add_vuln_source,
            commands::get_watchlist,
            commands::add_product,
            commands::delete_product,
            commands::import_sbom,
            commands::delete_project,
            commands::set_products_notify,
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
            commands::get_settings,
            commands::get_database_size,
            commands::update_settings,
            commands::set_source_interval,
            commands::set_online,
            commands::read_article,
            commands::load_article_image,
            commands::open_article_link,
            commands::set_article_kept,
            commands::pick_opml,
            commands::confirm_opml_import,
            commands::cancel_pending,
            commands::export_opml,
            commands::export_backup,
            commands::pick_backup,
            commands::confirm_restore,
            commands::list_keywords,
            commands::add_keyword,
            commands::delete_keyword,
            commands::set_source_notify,
            commands::set_category_notify,
            commands::get_autostart,
            commands::set_autostart,
            summary::commands::get_ai_settings,
            summary::commands::update_ai_settings,
            summary::commands::list_ollama_models,
            summary::commands::set_claude_key,
            summary::commands::delete_claude_key,
            summary::commands::summarize_article,
            summary::commands::cancel_summary,
            update::check_update,
            update::install_update,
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
