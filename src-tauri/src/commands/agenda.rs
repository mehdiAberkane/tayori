//! Agenda des sorties de la semaine et ses rappels.

use serde::Serialize;
use tauri::{AppHandle, Runtime, State};
use tauri_plugin_opener::OpenerExt;

use super::{AppDb, AppNet, lock, now};
use crate::agenda::covers::Covers;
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
        let title = db.series_title(series_id)?.ok_or_else(unknown)?;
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
    series_id: i64,
) -> Result<String, String> {
    let cover = lock(&db)?
        .series_cover(series_id)?
        .ok_or_else(|| "pas d'affiche pour cette série".to_owned())?;
    covers.load(&net.0, &cover).await
}

/// Ouvre la page d'une série dans le navigateur. La fenêtre ne donne qu'un numéro
/// connu de l'agenda : l'adresse est faite ici.
#[tauri::command(async)]
pub fn open_series<R: Runtime>(
    app: AppHandle<R>,
    db: State<'_, AppDb>,
    series_id: i64,
) -> Result<(), String> {
    lock(&db)?.series_title(series_id)?.ok_or_else(unknown)?;
    app.opener()
        .open_url(anilist::series_url(series_id), None::<&str>)
        .map_err(|_| "impossible d'ouvrir le navigateur".to_owned())
}
