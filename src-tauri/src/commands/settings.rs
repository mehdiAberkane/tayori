//! Réglages.

use tauri::State;

use super::{AppDb, AppNet, AppScheduler, lock};
use crate::db::Settings;
use crate::refresh::schedule::{MAX_INTERVAL_MINUTES, MIN_INTERVAL_MINUTES};

/// Durée de conservation maximale réglable pour les articles lus, en jours.
pub const MAX_KEEP_READ_DAYS: u32 = 3650;

/// Intervalle en minutes, dans les bornes acceptées.
pub fn validate_interval(minutes: u32) -> Result<u32, String> {
    if (MIN_INTERVAL_MINUTES..=MAX_INTERVAL_MINUTES).contains(&minutes) {
        Ok(minutes)
    } else {
        Err(format!(
            "intervalle hors limites ({MIN_INTERVAL_MINUTES} minutes à {} jours)",
            MAX_INTERVAL_MINUTES / 1440
        ))
    }
}

pub fn validate_keep_read_days(days: u32) -> Result<u32, String> {
    if days <= MAX_KEEP_READ_DAYS {
        Ok(days)
    } else {
        Err(format!(
            "durée de conservation hors limites (0 à {MAX_KEEP_READ_DAYS} jours)"
        ))
    }
}

#[tauri::command(async)]
pub fn get_settings(db: State<'_, AppDb>) -> Result<Settings, String> {
    lock(&db)?.settings().map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn update_settings(
    db: State<'_, AppDb>,
    net: State<'_, AppNet>,
    scheduler: State<'_, AppScheduler>,
    refresh_interval_minutes: u32,
    keep_read_days: u32,
    load_images: bool,
    generic_user_agent: bool,
) -> Result<Settings, String> {
    let settings = Settings {
        refresh_interval_minutes: validate_interval(refresh_interval_minutes)?,
        keep_read_days: validate_keep_read_days(keep_read_days)?,
        load_images,
        generic_user_agent,
    };
    lock(&db)?
        .save_settings(&settings)
        .map_err(|e| e.to_string())?;
    // Le nouvel intervalle et le nettoyage s'appliquent tout de suite.
    net.0.set_generic_user_agent(settings.generic_user_agent);
    scheduler.0.purge_soon();
    scheduler.0.wake();
    Ok(settings)
}

/// Taille de la base sur le disque, en octets.
#[tauri::command(async)]
pub fn get_database_size(db: State<'_, AppDb>) -> Result<u64, String> {
    lock(&db)?.size_bytes().map_err(|e| e.to_string())
}

/// Intervalle propre à une source, ou `None` pour suivre les réglages.
#[tauri::command(async)]
pub fn set_source_interval(
    db: State<'_, AppDb>,
    scheduler: State<'_, AppScheduler>,
    source_id: i64,
    minutes: Option<u32>,
) -> Result<bool, String> {
    let minutes = minutes.map(validate_interval).transpose()?;
    let changed = lock(&db)?
        .set_source_interval(source_id, minutes)
        .map_err(|e| e.to_string())?;
    scheduler.0.wake();
    Ok(changed)
}
