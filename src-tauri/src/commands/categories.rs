//! Catégories et classement des sources.

use tauri::State;

use super::{AppDb, lock, read};
use crate::db::Category;
use crate::feeds::clean_text;

/// Longueur maximale d'un nom de catégorie.
pub const MAX_CATEGORY_NAME_CHARS: usize = 60;

/// Nom de catégorie : texte brut, non vide, longueur bornée.
pub fn validate_category_name(name: &str) -> Result<String, String> {
    let clean: String = clean_text(name)
        .chars()
        .take(MAX_CATEGORY_NAME_CHARS)
        .collect();
    if clean.is_empty() {
        Err("le nom de la catégorie ne peut pas être vide".to_owned())
    } else {
        Ok(clean)
    }
}

/// Couleur : `#rrggbb` seulement (elle finit dans un style de la fenêtre).
pub fn validate_color(color: Option<&str>) -> Result<Option<String>, String> {
    match color {
        None => Ok(None),
        Some(c) => {
            let c = c.trim();
            let valid = c.len() == 7
                && c.starts_with('#')
                && c[1..].chars().all(|ch| ch.is_ascii_hexdigit());
            if valid {
                Ok(Some(c.to_ascii_lowercase()))
            } else {
                Err("couleur invalide (attendu : #rrggbb)".to_owned())
            }
        }
    }
}

#[tauri::command(async)]
pub fn list_categories(db: State<'_, AppDb>) -> Result<Vec<Category>, String> {
    read(&db)?.list_categories().map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn create_category(
    db: State<'_, AppDb>,
    name: String,
    color: Option<String>,
) -> Result<Category, String> {
    let name = validate_category_name(&name)?;
    let color = validate_color(color.as_deref())?;
    let db = lock(&db)?;
    let id = db
        .insert_category(&name, color.as_deref())
        .map_err(|e| e.to_string())?;
    db.get_category(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "catégorie introuvable après l'ajout".to_owned())
}

#[tauri::command(async)]
pub fn rename_category(db: State<'_, AppDb>, id: i64, name: String) -> Result<bool, String> {
    let name = validate_category_name(&name)?;
    lock(&db)?
        .rename_category(id, &name)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn set_category_color(
    db: State<'_, AppDb>,
    id: i64,
    color: Option<String>,
) -> Result<bool, String> {
    let color = validate_color(color.as_deref())?;
    lock(&db)?
        .set_category_color(id, color.as_deref())
        .map_err(|e| e.to_string())
}

/// Supprime une catégorie ; ses sources passent « Sans catégorie ».
#[tauri::command(async)]
pub fn delete_category(db: State<'_, AppDb>, id: i64) -> Result<bool, String> {
    lock(&db)?.delete_category(id).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn set_source_category(
    db: State<'_, AppDb>,
    source_id: i64,
    category_id: Option<i64>,
) -> Result<bool, String> {
    lock(&db)?
        .set_source_category(source_id, category_id)
        .map_err(|_| "cette catégorie n'existe plus".to_owned())
}
