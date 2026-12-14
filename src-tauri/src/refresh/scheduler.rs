//! Actualisation en arrière-plan : au lancement, puis toutes les minutes on
//! regarde quelles sources sont dues. Rien ne part quand le PC est hors
//! ligne : la fenêtre le signale et son retour relance un passage ; sans
//! fenêtre, on regarde à chaque tic si une route vers Internet existe.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::Serialize;
use tokio::sync::Notify;

use super::schedule::{PURGE_EVERY_SECS, due_sources, purge_limits};
use super::{RefreshReport, lock, refresh_sources};
use crate::db::Database;
use crate::net::FeedFetch;

/// Fréquence à laquelle on regarde si des sources sont dues.
pub const TICK: Duration = Duration::from_secs(60);

/// Ce que la fenêtre reçoit pour son indicateur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum RefreshEvent {
    Started { sources: usize },
    Finished { at: i64, report: RefreshReport },
}

/// État partagé entre la boucle et les commandes.
#[derive(Debug)]
pub struct Scheduler {
    /// Dit par la fenêtre ; `None` quand elle est fermée.
    online: Mutex<Option<bool>>,
    /// Le PC a-t-il une route vers Internet ?
    has_route: fn() -> bool,
    /// Le prochain passage actualise toutes les sources en bonne santé, pas
    /// seulement celles qui sont dues (« Actualiser » de la zone de notification).
    force: AtomicBool,
    wake: Notify,
    /// Un seul passage à la fois (automatique ou demandé).
    pass: tokio::sync::Mutex<()>,
    /// Date du dernier nettoyage ; `None` : à faire au prochain passage.
    last_purge: Mutex<Option<i64>>,
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new(|| true)
    }
}

impl Scheduler {
    pub fn new(has_route: fn() -> bool) -> Self {
        Self {
            online: Mutex::new(None),
            has_route,
            force: AtomicBool::new(false),
            wake: Notify::new(),
            pass: tokio::sync::Mutex::new(()),
            last_purge: Mutex::new(None),
        }
    }

    fn online(&self) -> std::sync::MutexGuard<'_, Option<bool>> {
        self.online
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn is_online(&self) -> bool {
        let told = *self.online();
        told.unwrap_or_else(self.has_route)
    }

    /// La fenêtre est fermée : ce qu'elle a dit ne vaut plus.
    pub fn forget_online(&self) {
        *self.online() = None;
    }

    /// Signalé par la fenêtre ; le retour en ligne relance un passage.
    pub fn set_online(&self, online: bool) {
        let was = self.online().replace(online);
        if online && was == Some(false) {
            self.wake.notify_one();
        }
    }

    /// Relance un passage (réglages changés…).
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// Relance un passage sur toutes les sources en bonne santé.
    pub fn refresh_now(&self) {
        self.force.store(true, Ordering::SeqCst);
        self.wake.notify_one();
    }

    /// Le prochain passage doit-il tout actualiser ? (remis à zéro)
    pub fn take_force(&self) -> bool {
        self.force.swap(false, Ordering::SeqCst)
    }

    fn last_purge(&self) -> std::sync::MutexGuard<'_, Option<i64>> {
        self.last_purge
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Le prochain passage nettoie la base sans attendre (durée de conservation
    /// changée).
    pub fn purge_soon(&self) {
        *self.last_purge() = None;
    }

    /// Faut-il nettoyer maintenant ? Une horloge qui recule ne bloque rien.
    fn purge_due(&self, now: i64) -> bool {
        self.last_purge()
            .is_none_or(|last| now < last || now - last >= PURGE_EVERY_SECS)
    }

    /// Verrou d'un passage, à prendre aussi pour une actualisation demandée.
    pub async fn lock_pass(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.pass.lock().await
    }
}

/// Un passage : actualise les sources dues puis, une fois par heure, nettoie la base.
/// `None` quand le PC est hors ligne ou qu'aucune source n'est due.
pub async fn run_pass<F: FeedFetch>(
    scheduler: &Scheduler,
    fetcher: &F,
    db: &Mutex<Database>,
    now: i64,
    at_launch: bool,
    emit: &(dyn Fn(RefreshEvent) + Sync),
) -> Option<RefreshReport> {
    if !scheduler.is_online() {
        return None;
    }
    let _pass = scheduler.lock_pass().await;
    let (settings, due) = {
        let db = lock(db);
        let settings = db.settings().ok()?;
        let states = db.schedule_states().ok()?;
        let due = due_sources(&states, now, settings.refresh_interval_minutes, at_launch);
        (settings, due)
    };
    let report = if due.is_empty() {
        None
    } else {
        emit(RefreshEvent::Started { sources: due.len() });
        let report = refresh_sources(fetcher, db, due, now).await;
        emit(RefreshEvent::Finished {
            at: now,
            report: report.clone(),
        });
        Some(report)
    };
    if scheduler.purge_due(now) {
        let mut db = lock(db);
        // Les réglages ont pu changer pendant l'actualisation.
        let keep_read_days = db.settings().unwrap_or(settings).keep_read_days;
        // Un nettoyage raté sera refait au passage suivant.
        if db
            .purge_articles(&purge_limits(now, keep_read_days), now)
            .and_then(|_| db.purge_digests(now))
            .and_then(|()| db.compact())
            .is_ok()
        {
            *scheduler.last_purge() = Some(now);
        }
    }
    report
}

/// Boucle sans fin : un passage au lancement, puis à chaque tic ou réveil.
pub async fn run_forever<F: FeedFetch>(
    scheduler: &Scheduler,
    fetcher: &F,
    db: &Mutex<Database>,
    clock: impl Fn() -> i64,
    emit: &(dyn Fn(RefreshEvent) + Sync),
) {
    let mut at_launch = true;
    loop {
        if scheduler.is_online() {
            let all = at_launch || scheduler.take_force();
            run_pass(scheduler, fetcher, db, clock(), all, emit).await;
            at_launch = false;
        }
        tokio::select! {
            () = tokio::time::sleep(TICK) => {}
            () = scheduler.wake.notified() => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sans_fenetre_la_route_vers_internet_decide() {
        let offline = Scheduler::new(|| false);
        assert!(!offline.is_online());
        offline.set_online(true);
        assert!(
            offline.is_online(),
            "la fenêtre a raison tant qu'elle est là"
        );
        offline.forget_online();
        assert!(!offline.is_online());

        let online = Scheduler::new(|| true);
        online.set_online(false);
        assert!(!online.is_online());
        online.forget_online();
        assert!(online.is_online());
    }
}
