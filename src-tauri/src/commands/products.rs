//! Produits surveillés.

use tauri::{AppHandle, Runtime, State};

use super::transfer::pick_file;
use super::{AppDb, lock, now};
use crate::products::{self, MAX_PRODUCTS, Watchlist, sbom};
use crate::transfer;

#[tauri::command(async)]
pub fn get_watchlist(db: State<'_, AppDb>) -> Result<Watchlist, String> {
    lock(&db)?.watchlist().map_err(|e| e.to_string())
}

/// Surveille un nom de produit.
#[tauri::command(async)]
pub fn add_product(db: State<'_, AppDb>, name: String) -> Result<Watchlist, String> {
    let label = products::validate_product(&name)?;
    let db = lock(&db)?;
    let list = db.watchlist().map_err(|e| e.to_string())?;
    if list.products.len() >= MAX_PRODUCTS {
        return Err(format!("{MAX_PRODUCTS} produits au plus"));
    }
    if !db.add_product(&label).map_err(|e| e.to_string())? {
        return Err("ce produit est déjà surveillé".to_owned());
    }
    db.watchlist().map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn delete_product(db: State<'_, AppDb>, id: i64) -> Result<Watchlist, String> {
    let db = lock(&db)?;
    db.delete_product(id).map_err(|e| e.to_string())?;
    db.watchlist().map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn delete_project(db: State<'_, AppDb>, id: i64) -> Result<Watchlist, String> {
    let db = lock(&db)?;
    db.delete_project(id).map_err(|e| e.to_string())?;
    db.watchlist().map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn set_products_notify(db: State<'_, AppDb>, notify: bool) -> Result<(), String> {
    lock(&db)?
        .set_products_notify(notify)
        .map_err(|e| e.to_string())
}

/// Lit un SBOM choisi par l'utilisateur et surveille ses dépendances : un nouveau
/// projet, ou celles de `project_id` remplacées. `None` si annulé.
#[tauri::command]
pub async fn import_sbom<R: Runtime>(
    app: AppHandle<R>,
    db: State<'_, AppDb>,
    project_id: Option<i64>,
) -> Result<Option<products::ImportReport>, String> {
    let Some(path) = pick_file(&app, "SBOM CycloneDX", &["json"]).await else {
        return Ok(None);
    };
    let (sbom, file_name) = tauri::async_runtime::spawn_blocking(move || {
        let bytes = transfer::read_capped(&path, sbom::MAX_SBOM_BYTES)?;
        Ok::<_, String>((sbom::parse(&bytes)?, sbom::name_from_file(&path)))
    })
    .await
    .map_err(|e| e.to_string())??;
    products::save_sbom(&mut *lock(&db)?, &sbom, file_name, project_id, now()).map(Some)
}
