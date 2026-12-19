//! Règles de tri des nouveaux articles.

use tauri::State;

use super::{AppDb, lock};
use crate::alerts::rules::{MAX_RULES, Rule};
use crate::db::Database;

/// Vérifie et enregistre une règle ; `false` si la même existe déjà.
pub(crate) fn save(db: &Database, rule: Rule) -> Result<bool, String> {
    let rule = rule.validated()?;
    let known = db.list_rules().map_err(|e| e.to_string())?;
    if known.iter().any(|k| Rule { id: 0, ..k.clone() } == rule) {
        return Ok(false);
    }
    if known.len() >= MAX_RULES {
        return Err(format!("{MAX_RULES} règles au plus"));
    }
    db.insert_rule(&rule).map_err(|e| e.to_string())?;
    Ok(true)
}

#[tauri::command(async)]
pub fn list_rules(db: State<'_, AppDb>) -> Result<Vec<Rule>, String> {
    lock(&db)?.list_rules().map_err(|e| e.to_string())
}

/// Ajoute une règle ; renvoie la liste à jour.
#[tauri::command(async)]
pub fn add_rule(db: State<'_, AppDb>, rule: Rule) -> Result<Vec<Rule>, String> {
    let db = lock(&db)?;
    if !save(&db, rule)? {
        return Err("cette règle existe déjà".to_owned());
    }
    db.list_rules().map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn delete_rule(db: State<'_, AppDb>, id: i64) -> Result<Vec<Rule>, String> {
    let db = lock(&db)?;
    db.delete_rule(id).map_err(|e| e.to_string())?;
    db.list_rules().map_err(|e| e.to_string())
}
