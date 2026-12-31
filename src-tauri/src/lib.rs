pub mod agenda;
pub mod alerts;
pub mod background;
pub mod commands;
pub mod db;
pub mod feeds;
pub mod fingerprint;
pub mod html;
pub mod kinds;
pub mod markdown;
pub mod net;
pub mod products;
pub mod reader;
pub mod refresh;
pub mod startup;
pub mod summary;
pub mod sync;
pub mod transfer;
pub mod tray;
pub mod update;
pub mod window;

use std::sync::{Arc, Mutex};

use commands::{AppDb, AppNet, AppScheduler};
use refresh::scheduler::{self, RefreshEvent, Scheduler};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, RunEvent, Runtime};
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

/// Toutes les commandes que la fenêtre peut appeler ; chacune est aussi déclarée
/// dans `build.rs` et autorisée dans `capabilities/default.json`.
macro_rules! app_handler {
    () => {
        tauri::generate_handler![
            get_app_info,
            commands::sources::discover_feeds,
            commands::sources::preview_page,
            commands::sources::add_source,
            commands::sources::add_vuln_source,
            commands::products::get_watchlist,
            commands::products::add_product,
            commands::products::delete_product,
            commands::products::import_sbom,
            commands::products::delete_project,
            commands::products::set_products_notify,
            commands::sources::list_sources,
            commands::sources::rename_source,
            commands::sources::delete_source,
            commands::refresh::refresh_all_sources,
            commands::refresh::refresh_source,
            commands::articles::list_articles,
            commands::articles::list_article_twins,
            commands::articles::unread_counts,
            commands::articles::set_article_read,
            commands::articles::mark_all_read,
            commands::reader::open_article,
            commands::categories::list_categories,
            commands::categories::create_category,
            commands::categories::rename_category,
            commands::categories::set_category_color,
            commands::categories::delete_category,
            commands::categories::set_source_category,
            commands::settings::get_settings,
            commands::settings::get_database_size,
            commands::settings::update_settings,
            commands::settings::set_source_interval,
            commands::refresh::set_online,
            commands::reader::read_article,
            commands::full_text::load_full_article,
            commands::full_text::set_source_load_full,
            commands::reader::load_article_image,
            commands::reader::open_article_link,
            commands::articles::set_article_kept,
            commands::articles::set_article_triage,
            commands::cves::cve_sheet,
            commands::agenda::search_series,
            commands::cards::feed_cards,
            commands::cards::set_feed_cards,
            commands::cards::load_article_thumbnail,
            commands::highlights::add_highlight,
            commands::highlights::set_highlight_note,
            commands::highlights::delete_highlight,
            commands::highlights::list_highlights,
            commands::highlights::export_highlights,
            commands::searches::saved_searches,
            commands::searches::save_search,
            commands::searches::delete_saved_search,
            commands::transfer::pick_opml,
            commands::transfer::confirm_opml_import,
            commands::transfer::cancel_pending,
            commands::transfer::export_opml,
            commands::health::sources_health,
            commands::health::adopt_source_address,
            commands::export::export_articles,
            commands::export::export_article,
            commands::transfer::export_backup,
            commands::transfer::pick_backup,
            commands::transfer::confirm_restore,
            commands::alerts::list_keywords,
            commands::alerts::add_keyword,
            commands::alerts::delete_keyword,
            commands::rules::list_rules,
            commands::rules::add_rule,
            commands::rules::delete_rule,
            commands::alerts::set_source_notify,
            commands::alerts::set_category_notify,
            commands::alerts::get_autostart,
            commands::alerts::set_autostart,
            summary::commands::get_ai_settings,
            summary::commands::update_ai_settings,
            summary::commands::list_ollama_models,
            summary::commands::set_claude_key,
            summary::commands::delete_claude_key,
            summary::commands::summarize_article,
            summary::commands::cancel_summary,
            summary::commands::get_digests,
            summary::commands::start_digest,
            summary::commands::cancel_digest,
            commands::appearance::get_appearance,
            commands::appearance::set_appearance,
            commands::appearance::set_title_bar,
            commands::appearance::set_glass,
            commands::appearance::get_background,
            commands::appearance::pick_background,
            commands::appearance::set_background,
            commands::agenda::get_agenda,
            commands::agenda::set_agenda_enabled,
            commands::agenda::set_reminder,
            commands::agenda::open_series,
            commands::agenda::load_series_cover,
            commands::sync::sync_status,
            commands::sync::pick_sync_folder,
            commands::sync::confirm_sync,
            commands::sync::sync_now,
            commands::sync::stop_sync,
            update::check_update,
            update::install_update,
        ]
    };
}

/// États partagés par les commandes.
fn manage_states<R: Runtime>(
    app: &impl Manager<R>,
    database: db::Database,
    reader: Option<db::Database>,
) -> Result<(), Box<dyn std::error::Error>> {
    let fetcher = net::Fetcher::new()?;
    fetcher.set_generic_user_agent(database.settings()?.generic_user_agent);
    let place = window::LastPlace::from_saved(database.window_place()?.as_deref());
    app.manage(AppDb(Mutex::new(database), reader.map(Mutex::new)));
    app.manage(AppNet(fetcher));
    app.manage(AppScheduler(Arc::new(Scheduler::new(net::has_route))));
    app.manage(reader::images::ArticleImages::default());
    app.manage(commands::cards::Thumbnails::default());
    app.manage(commands::AppPending::default());
    app.manage(update::AppUpdate::default());
    app.manage(place);
    app.manage(sync::service::AppSync::default());
    app.manage(summary::Summarizer::new()?);
    app.manage(summary::digest::DigestRun::default());
    app.manage(agenda::Agenda::default());
    app.manage(agenda::covers::Covers::default());
    Ok(())
}

fn show_notice<R: Runtime>(app: &AppHandle<R>, notice: alerts::notify::Notice) {
    let _ = app
        .notification()
        .builder()
        .title(notice.title)
        .body(notice.body)
        .show();
}

/// Tient l'agenda à jour et annonce les sorties du jour, fenêtre ouverte ou non.
async fn watch_agenda<R: Runtime>(app: AppHandle<R>) {
    let (db, agenda) = (app.state::<AppDb>(), app.state::<agenda::Agenda>());
    let net = app.state::<AppNet>().0.clone();
    let scheduler = Arc::clone(&app.state::<AppScheduler>().0);
    loop {
        if scheduler.is_online() && agenda::refresh(&agenda, &net, &db.0, commands::now()).await {
            let _ = app.emit("agenda", ());
        }
        if let Some(notice) = agenda::notice(&db.0, commands::now()) {
            show_notice(&app, notice);
        }
        agenda.next(agenda::is_enabled(&db.0)).await;
    }
}

pub fn run() {
    tauri::Builder::default()
        // Instance unique (en premier) : relancer Tayori ramène la fenêtre
        // déjà ouverte au lieu d'en ouvrir une seconde.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if !startup::is_minimized(args) {
                window::show(app);
            }
        }))
        // Notifications, lancement au démarrage : utilisés depuis Rust
        // seulement, aucune permission notification ni autostart pour la fenêtre.
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![startup::MINIMIZED_ARG]),
        ))
        // Ouverture des liens depuis Rust seulement : aucune permission opener
        // n'est donnée à la fenêtre (voir commands::reader).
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
            // Sans elle, la connexion qui écrit sert aussi à lire, comme avant.
            let reader = db::Database::open_reader(&path).ok();
            manage_states(app, database, reader)?;

            // Après les états ci-dessus : la page appelle les commandes dès son chargement.
            let minimized = startup::is_minimized(std::env::args());
            if startup::opens_window(app.handle(), minimized) {
                window::create(app.handle())?;
            }
            tray::create(app.handle())?;
            startup::upgrade_autostart(app.handle());

            // Actualisation en arrière-plan : au lancement, puis selon les
            // intervalles. La fenêtre reçoit un événement « refresh » ; les
            // nouveaux articles d'un passage donnent au plus une notification.
            let handle = app.handle().clone();
            let fetcher = app.state::<AppNet>().0.clone();
            let scheduler = Arc::clone(&app.state::<AppScheduler>().0);
            let watcher = alerts::Watcher::default();
            tauri::async_runtime::spawn(async move {
                let db = handle.state::<AppDb>();
                let emit = |event: RefreshEvent| {
                    match &event {
                        RefreshEvent::Started { .. } => watcher.start(&db.0),
                        RefreshEvent::Finished { .. } => {
                            if let Some(notice) = watcher.finish(&db.0) {
                                show_notice(&handle, notice);
                            }
                            tray::update_unread(&handle);
                        }
                    }
                    let _ = handle.emit("refresh", event);
                };
                scheduler::run_forever(&scheduler, &fetcher, &db.0, commands::now, &emit).await;
            });
            tauri::async_runtime::spawn(watch_agenda(app.handle().clone()));
            tauri::async_runtime::spawn(sync::service::run_forever(app.handle().clone()));
            Ok(())
        })
        .on_window_event(window::on_event)
        .invoke_handler(app_handler!())
        .build(tauri::generate_context!())
        .expect("erreur au lancement de Tayori")
        .run(|app, event| match event {
            // Plus de fenêtre : Tayori reste dans la zone de notification et
            // continue d'actualiser. « Quitter » et une mise à jour donnent un code.
            RunEvent::ExitRequested {
                code: None, api, ..
            } => api.prevent_exit(),
            // Clic sur l'icône du Dock.
            #[cfg(target_os = "macos")]
            RunEvent::Reopen {
                has_visible_windows: false,
                ..
            } => window::show(app),
            RunEvent::Exit => {
                window::on_exit(app);
                sync::service::on_exit(app);
            }
            _ => {}
        });
}

#[cfg(test)]
mod ipc_tests;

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
