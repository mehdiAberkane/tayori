pub mod db;

use std::sync::Mutex;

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

/// Base partagée par les commandes ; une seule connexion, protégée par un verrou.
pub struct AppDb(pub Mutex<db::Database>);

pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let path = app.path().app_data_dir()?.join(db::DB_FILE_NAME);
            let database = db::Database::open(&path)?;
            app.manage(AppDb(Mutex::new(database)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![get_app_info])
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
