//! Agenda des sorties de la semaine (les animes, pour l'instant).
//!
//! Coupé par défaut : rien n'est demandé tant que l'utilisateur ne l'a pas activé. La
//! base ne garde que la semaine affichée et les rappels. Un rappel donne, le jour de la
//! sortie, une seule notification pour toutes les sorties du jour.

pub mod anilist;
pub mod covers;
pub mod search;

use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use tokio::sync::Notify;

use crate::alerts::notify::{LISTED_TITLES, MAX_LINE_CHARS, MAX_TITLE_CHARS, Notice, safe_line};
use crate::db::{Database, DueRelease};
use crate::net::{NetError, PostJson};
use crate::refresh::lock;

/// Jours affichés, aujourd'hui compris.
pub const DAYS: u32 = 7;
/// Entre deux demandes réussies.
pub const REFRESH_EVERY_SECS: i64 = 6 * 3600;
/// Après un échec, si le site ne dit pas combien de temps attendre.
pub const RETRY_AFTER_SECS: i64 = 30 * 60;
/// Heure locale à partir de laquelle la notification du jour peut partir.
pub const NOTIFY_FROM_HOUR: u32 = 8;
pub const MAX_REMINDERS: usize = 200;
/// Un rappel sans aucune sortie depuis ce temps est oublié.
pub const FORGET_REMINDER_AFTER_SECS: i64 = 180 * 24 * 3600;
pub const TICK: Duration = Duration::from_secs(60);

#[derive(Debug, Default)]
struct State {
    /// Pas de nouvelle demande avant cette date, après un échec.
    wait_until: Option<i64>,
    error: Option<String>,
    /// Dernière recherche sur AniList, le temps de choisir un rappel (TAY-72).
    found: Vec<search::Found>,
}

#[derive(Debug, Default)]
pub struct Agenda {
    state: Mutex<State>,
    wake: Notify,
}

impl Agenda {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn error(&self) -> Option<String> {
        self.state().error.clone()
    }

    /// Garde les résultats de la dernière recherche, à la place des précédents.
    pub fn remember_found(&self, found: &[search::Found]) {
        let mut kept = found.to_vec();
        kept.truncate(search::MAX_FOUND);
        self.state().found = kept;
    }

    /// Une série de la dernière recherche.
    pub fn found(&self, series_id: i64) -> Option<search::Found> {
        self.state()
            .found
            .iter()
            .find(|f| f.series_id == series_id)
            .cloned()
    }

    /// L'agenda vient d'être activé ou coupé : repart de zéro, sans attendre.
    pub fn restart(&self) {
        *self.state() = State::default();
        self.wake.notify_one();
    }

    /// Attend le prochain tic, ou `restart`. Coupé, l'agenda n'a rien à faire :
    /// il attend seulement d'être activé (TAY-61).
    pub async fn next(&self, enabled: bool) {
        if !enabled {
            return self.wake.notified().await;
        }
        tokio::select! {
            () = tokio::time::sleep(TICK) => {}
            () = self.wake.notified() => {}
        }
    }

    fn due(&self, fetched_at: Option<i64>, now: i64) -> bool {
        // Une horloge qui recule ne bloque rien.
        let waiting = self.state().wait_until.is_some_and(|until| {
            now < until && until - now <= crate::net::MAX_RETRY_AFTER_SECS as i64
        });
        !waiting && fetched_at.is_none_or(|at| now < at || now - at >= REFRESH_EVERY_SECS)
    }
}

fn explain(error: &NetError) -> String {
    match error {
        // AniList répond 403 quand il coupe son service.
        NetError::HttpStatus(403) => "AniList est momentanément indisponible".to_owned(),
        other => format!("AniList : {other}"),
    }
}

/// Redemande la semaine si c'est le moment. Vrai si quelque chose a changé.
pub async fn refresh<N: PostJson>(
    agenda: &Agenda,
    net: &N,
    db: &Mutex<Database>,
    now: i64,
) -> bool {
    let window = {
        let db = lock(db);
        let Ok(status) = db.agenda_status() else {
            return false;
        };
        if !status.enabled || !agenda.due(status.fetched_at, now) {
            return false;
        }
        db.local_days(now, DAYS)
    };
    let Ok((from, to)) = window else {
        return false;
    };
    let result = anilist::releases(net, from, to).await;
    let mut db = lock(db);
    // Coupé pendant la demande : rien n'est gardé.
    if !db.agenda_status().is_ok_and(|s| s.enabled) {
        return false;
    }
    let result = result.map_err(|e| {
        let wait = match e {
            NetError::RetryLater { after_secs } => i64::try_from(after_secs).unwrap_or(i64::MAX),
            _ => RETRY_AFTER_SECS,
        };
        (explain(&e), wait)
    });
    let result = result.and_then(|releases| {
        db.save_releases(&releases, now)
            .map_err(|e| (e.to_string(), RETRY_AFTER_SECS))
    });
    let mut state = agenda.state();
    // La dernière recherche reste : l'utilisateur est peut-être en train de choisir.
    let found = std::mem::take(&mut state.found);
    *state = match result {
        Ok(()) => State {
            found,
            ..State::default()
        },
        Err((error, wait)) => State {
            wait_until: Some(now.saturating_add(wait)),
            error: Some(error),
            found,
        },
    };
    true
}

/// La notification des sorties du jour, une seule fois par sortie.
/// Vrai si l'agenda est activé ; une base illisible le laisse tourner.
pub fn is_enabled(db: &Mutex<Database>) -> bool {
    lock(db).agenda_status().map_or(true, |s| s.enabled)
}

pub fn notice(db: &Mutex<Database>, now: i64) -> Option<Notice> {
    let due = lock(db).take_due_releases(now, NOTIFY_FROM_HOUR).ok()?;
    plan(&due)
}

fn plan(due: &[DueRelease]) -> Option<Notice> {
    let name = |r: &DueRelease| {
        let episode = r.episode.map(|n| format!("épisode {n}"));
        match episode {
            // Le numéro d'abord compté : un long titre ne le fait pas disparaître.
            Some(episode) => {
                let room = MAX_LINE_CHARS - episode.chars().count() - 10;
                format!("{}, {episode}", safe_line(&r.title, room))
            }
            None => safe_line(&r.title, MAX_LINE_CHARS - 10),
        }
    };
    match due {
        [] => None,
        [one] => Some(Notice {
            title: format!("Sortie aujourd'hui à {}", one.time),
            body: name(one),
        }),
        many => {
            let mut lines: Vec<String> = many
                .iter()
                .take(LISTED_TITLES)
                .map(|r| format!("{} · {}", r.time, name(r)))
                .collect();
            match many.len().saturating_sub(LISTED_TITLES) {
                0 => {}
                1 => lines.push("… et 1 autre".to_owned()),
                rest => lines.push(format!("… et {rest} autres")),
            }
            Some(Notice {
                title: safe_line(
                    &format!("{} sorties aujourd'hui", many.len()),
                    MAX_TITLE_CHARS,
                ),
                body: lines.join("\n"),
            })
        }
    }
}

#[cfg(test)]
mod tests;
