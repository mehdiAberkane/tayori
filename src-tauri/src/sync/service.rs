//! La synchronisation dans l'application : un passage par minute, un à la
//! demande, et une dernière écriture à la sortie.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager, Runtime};

use super::{Outcome, lock, pass};
use crate::commands::{AppDb, AppScheduler, now};
use crate::db::SyncKey;

const EVERY: Duration = Duration::from_secs(60);
/// À la sortie, un dossier qui ne répond pas ne retient pas l'application.
const EXIT_WAIT: Duration = Duration::from_secs(3);

/// État de la synchronisation, partagé par les commandes.
pub struct AppSync {
    /// Nom de cet ordinateur, montré sur les autres.
    pub computer: String,
    /// Dossier choisi, en attente de confirmation.
    pub pending: Mutex<Option<PathBuf>>,
    /// Un seul passage à la fois.
    running: Mutex<()>,
}

impl Default for AppSync {
    fn default() -> Self {
        Self {
            computer: super::file::clean_name(&computer_name()),
            pending: Mutex::default(),
            running: Mutex::default(),
        }
    }
}

impl AppSync {
    /// Attend la fin du passage en cours et empêche le suivant.
    pub fn alone(&self) -> MutexGuard<'_, ()> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(target_os = "macos")]
fn computer_name() -> String {
    std::process::Command::new("/usr/sbin/scutil")
        .args(["--get", "ComputerName"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

#[cfg(not(target_os = "macos"))]
fn computer_name() -> String {
    ["COMPUTERNAME", "HOSTNAME"]
        .iter()
        .find_map(|name| std::env::var(name).ok())
        .unwrap_or_default()
}

/// Un passage, sur le fil qui l'appelle. Le résultat est noté pour les Réglages.
pub fn run<R: Runtime>(app: &AppHandle<R>, read_others: bool) -> Result<Outcome, String> {
    let (db, sync) = (app.state::<AppDb>(), app.state::<AppSync>());
    let _one = sync.alone();
    if super::folder(&lock(&db.0))?.is_none() {
        return Ok(Outcome::default());
    }
    let at = now();
    let result = pass(&db.0, &sync.computer, at.saturating_mul(1000), read_others);
    {
        let db = lock(&db.0);
        let error = result.as_ref().err().map_or("", String::as_str);
        let _ = db.sync_set(SyncKey::LastError, error);
        if result.is_ok() {
            let _ = db.sync_set(SyncKey::LastAt, &at.to_string());
        }
    }
    if let Ok(outcome) = &result
        && outcome.changed
    {
        // Les sources reçues sont lues tout de suite, et la fenêtre se met à jour.
        app.state::<AppScheduler>().0.wake();
        let _ = app.emit("synced", outcome.items);
    }
    result
}

/// `run` hors du fil du réseau : un dossier partagé peut mettre du temps à répondre.
pub async fn run_in_background<R: Runtime>(app: &AppHandle<R>) -> Result<Outcome, String> {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || run(&app, true))
        .await
        .map_err(|_| "synchronisation interrompue".to_owned())?
}

/// Un passage par minute, tant que Tayori tourne. Arrêtée, elle ne coûte qu'une
/// lecture de réglage.
pub async fn run_forever<R: Runtime>(app: AppHandle<R>) {
    loop {
        let _ = run_in_background(&app).await;
        tokio::time::sleep(EVERY).await;
    }
}

/// À la sortie : les derniers changements partent, sans attendre plus de
/// `EXIT_WAIT`.
pub fn on_exit<R: Runtime>(app: &AppHandle<R>) {
    let (done, wait) = mpsc::channel();
    let app = app.clone();
    std::thread::spawn(move || {
        let _ = run(&app, false);
        let _ = done.send(());
    });
    let _ = wait.recv_timeout(EXIT_WAIT);
}
