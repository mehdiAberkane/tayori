//! Agenda des sorties de la semaine et ses rappels.

use serde::Serialize;
use tauri::{AppHandle, Runtime, State};
use tauri_plugin_opener::OpenerExt;

use super::{AppDb, AppNet, lock, now};
use crate::agenda::covers::Covers;
use crate::agenda::search::{self, Found, MAX_SEARCH_CHARS, MIN_SEARCH_CHARS};
use crate::agenda::{Agenda, DAYS, MAX_REMINDERS, NOTIFY_FROM_HOUR, anilist};
use crate::db::{Database, Release, Reminder};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgendaView {
    pub enabled: bool,
    /// Dernière réponse reçue.
    pub fetched_at: Option<i64>,
    /// Pourquoi la dernière demande a échoué.
    pub error: Option<String>,
    pub releases: Vec<Release>,
    pub reminders: Vec<Reminder>,
}

fn view(db: &Database, agenda: &Agenda) -> Result<AgendaView, String> {
    let status = db.agenda_status()?;
    let (today, _) = db.local_days(now(), DAYS)?;
    Ok(AgendaView {
        enabled: status.enabled,
        fetched_at: status.fetched_at,
        error: agenda.error(),
        releases: db.list_releases(today)?,
        reminders: db.list_reminders()?,
    })
}

#[tauri::command(async)]
pub fn get_agenda(db: State<'_, AppDb>, agenda: State<'_, Agenda>) -> Result<AgendaView, String> {
    let db = lock(&db)?;
    view(&db, &agenda)
}

/// Activé, l'agenda demande la semaine à AniList ; coupé, il n'en garde rien.
#[tauri::command(async)]
pub fn set_agenda_enabled(
    db: State<'_, AppDb>,
    agenda: State<'_, Agenda>,
    enabled: bool,
) -> Result<AgendaView, String> {
    let mut db = lock(&db)?;
    db.set_agenda_enabled(enabled)?;
    agenda.restart();
    view(&db, &agenda)
}

/// Demande, ou retire, la notification du jour de sortie d'une série.
#[tauri::command(async)]
pub fn set_reminder(
    db: State<'_, AppDb>,
    agenda: State<'_, Agenda>,
    series_id: i64,
    remind: bool,
) -> Result<AgendaView, String> {
    let db = lock(&db)?;
    if remind {
        let title = match db.series_title(series_id)? {
            Some(title) => title,
            None => agenda
                .found(series_id)
                .map(|f| f.title)
                .ok_or_else(unknown)?,
        };
        let now = now();
        if !db.add_reminder(&Reminder { series_id, title }, now)? {
            return Err(format!("{MAX_REMINDERS} rappels au plus"));
        }
        db.skip_today(series_id, now, NOTIFY_FROM_HOUR)?;
    } else {
        db.delete_reminder(series_id)?;
    }
    view(&db, &agenda)
}

/// Cherche une série sur AniList, à la demande de l'utilisateur (TAY-72).
/// Seulement agenda activé : sinon rien n'est demandé à AniList.
#[tauri::command]
pub async fn search_series(
    db: State<'_, AppDb>,
    net: State<'_, AppNet>,
    agenda: State<'_, Agenda>,
    text: String,
) -> Result<Vec<Found>, String> {
    let text = search::valid_search(&text).ok_or_else(|| {
        format!("de {MIN_SEARCH_CHARS} à {MAX_SEARCH_CHARS} caractères pour chercher une série")
    })?;
    if !lock(&db)?.agenda_status()?.enabled {
        return Err("l'agenda est coupé".to_owned());
    }
    let found = search::search(&net.0, text)
        .await
        .map_err(|e| format!("recherche sur AniList impossible : {e}"))?;
    agenda.remember_found(&found);
    Ok(found)
}

fn unknown() -> String {
    "cette série n'est plus dans l'agenda".to_owned()
}

/// Affiche d'une série de la semaine, en adresse `data:`. Comme pour
/// `open_series`, la fenêtre ne donne qu'un numéro : l'adresse est celle
/// qu'AniList a donnée et que Tayori a vérifiée.
#[tauri::command]
pub async fn load_series_cover(
    db: State<'_, AppDb>,
    net: State<'_, AppNet>,
    covers: State<'_, Covers>,
    agenda: State<'_, Agenda>,
    series_id: i64,
) -> Result<String, String> {
    let cover = match lock(&db)?.series_cover(series_id)? {
        Some(cover) => Some(cover),
        None => agenda.found(series_id).and_then(|f| f.cover),
    }
    .ok_or_else(|| "pas d'affiche pour cette série".to_owned())?;
    covers.load(&net.0, &cover).await
}

/// Ouvre la page d'une série dans le navigateur. La fenêtre ne donne qu'un numéro
/// connu de l'agenda : l'adresse est faite ici.
#[tauri::command(async)]
pub fn open_series<R: Runtime>(
    app: AppHandle<R>,
    db: State<'_, AppDb>,
    agenda: State<'_, Agenda>,
    series_id: i64,
) -> Result<(), String> {
    if lock(&db)?.series_title(series_id)?.is_none() && agenda.found(series_id).is_none() {
        return Err(unknown());
    }
    app.opener()
        .open_url(anilist::series_url(series_id), None::<&str>)
        .map_err(|_| "impossible d'ouvrir le navigateur".to_owned())
}
