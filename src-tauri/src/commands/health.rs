//! Santé des sources : état de chacune, et adoption d'une nouvelle adresse.

use tauri::State;

use super::sources::validate_feed_url;
use super::{AppDb, AppScheduler, lock, now, read};
use crate::db::{Database, Source};
use crate::refresh::health::{SourceHealth, assess, window_start};

pub(crate) fn all(db: &Database, now: i64) -> Result<Vec<SourceHealth>, String> {
    let settings = db.settings().map_err(|e| e.to_string())?;
    let start = window_start(now, settings.keep_read_days);
    let publications = db.publications(start).map_err(|e| e.to_string())?;
    let reads_since = db.read_stats_since().map_err(|e| e.to_string())?;
    // Les deux listes sont rangées par identifiant de source.
    let states = db.schedule_states().map_err(|e| e.to_string())?;
    Ok(publications
        .iter()
        .zip(&states)
        .map(|(p, state)| {
            assess(
                p,
                state,
                settings.refresh_interval_minutes,
                now,
                (start, reads_since),
            )
        })
        .collect())
}

#[tauri::command(async)]
pub fn sources_health(db: State<'_, AppDb>) -> Result<Vec<SourceHealth>, String> {
    all(&*read(&db)?, now())
}

/// Adopte la nouvelle adresse d'une source déplacée. La fenêtre ne donne que le
/// numéro de la source : l'adresse est celle notée par Rust, revérifiée ici.
pub(crate) fn adopt(db: &Database, id: i64) -> Result<Source, String> {
    let gone = || "cette source n'existe plus".to_owned();
    let source = db
        .get_source(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(gone)?;
    let to = source
        .moved_to
        .ok_or_else(|| "cette source n'a pas de nouvelle adresse".to_owned())?;
    let to = validate_feed_url(&to)?;
    db.set_feed_url(id, to.as_str()).map_err(|e| match e {
        crate::db::DbError::SourceAlreadyExists => {
            "une autre source suit déjà cette adresse : celle-ci peut être supprimée".to_owned()
        }
        e => e.to_string(),
    })?;
    db.get_source(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(gone)
}

#[tauri::command(async)]
pub fn adopt_source_address(
    db: State<'_, AppDb>,
    scheduler: State<'_, AppScheduler>,
    id: i64,
) -> Result<Source, String> {
    let source = adopt(&*lock(&db)?, id)?;
    scheduler.0.wake();
    Ok(source)
}
