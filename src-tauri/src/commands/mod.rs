//! Commandes appelées par la fenêtre, par domaine. Chacune valide ses arguments :
//! la fenêtre n'est pas plus fiable qu'un flux.

pub mod agenda;
pub mod alerts;
pub mod appearance;
pub mod articles;
pub mod categories;
pub mod export;
pub mod full_text;
pub mod health;
pub mod products;
pub mod reader;
pub mod refresh;
pub mod rules;
pub mod settings;
pub mod sources;
pub mod transfer;

use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::db::Database;
use crate::net::Fetcher;
use crate::refresh::scheduler::Scheduler;

pub use transfer::AppPending;

/// Base partagée par les commandes ; une seule connexion, protégée par un verrou.
pub struct AppDb(pub Mutex<Database>);

/// Client réseau partagé.
pub struct AppNet(pub Fetcher);

/// Actualisation en arrière-plan.
pub struct AppScheduler(pub std::sync::Arc<Scheduler>);

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs().try_into().unwrap_or(i64::MAX))
}

pub(super) fn lock(db: &AppDb) -> Result<MutexGuard<'_, Database>, String> {
    db.0.lock()
        .map_err(|_| "la base est indisponible : relancez l'application".to_owned())
}

#[cfg(test)]
mod export_tests;
#[cfg(test)]
mod health_tests;
#[cfg(test)]
mod tests;
