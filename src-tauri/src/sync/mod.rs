//! Synchronisation entre ordinateurs par un dossier partagé (TAY-79), Google
//! Drive ou autre. Tayori ne parle à aucun service : il lit et écrit des fichiers
//! dans ce dossier, qu'une autre application transporte.
//!
//! - Chaque ordinateur garde sa base. Il n'écrit que son fichier, qui contient
//!   tout l'état commun qu'il connaît, suppressions comprises, et lit ceux des autres.
//! - Pour un même élément, le dernier changement gagne. Son heure dépasse
//!   toujours celles déjà vues, pour qu'une horloge en retard ne fasse pas perdre
//!   un changement ; à égalité, l'identifiant de l'ordinateur départage. Le résultat
//!   est donc le même partout, quel que soit l'ordre de lecture.
//! - Les changements faits ici se trouvent en comparant la base à ce qu'elle
//!   contenait au dernier passage : aucune commande n'a à y penser.

mod contents;
mod file;
mod items;
mod marks;
mod own;
mod peers;
mod personal;
pub mod service;
mod state;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::Serialize;

use crate::db::{Database, DbError, SyncItem, SyncKey};
pub use file::is_contents_file;
use items::{Id, LocalItem};
use own::{ToWrite, own_device, prepare};
use peers::{Read, read_peers};
use state::State;

/// Traces de suppression gardées par type : une source supprimée ne revient pas
/// d'un ordinateur resté longtemps éteint.
const MAX_DELETIONS: usize = 5_000;

fn text(e: DbError) -> String {
    e.to_string()
}

fn lock(db: &Mutex<Database>) -> MutexGuard<'_, Database> {
    db.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ce qu'un passage a changé dans la base.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Outcome {
    pub changed: bool,
    /// Autre chose que des articles : les Réglages ouverts sont à relire.
    pub items: bool,
}

/// Ce que ferait la première fusion.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncPreview {
    pub folder: String,
    /// Noms des autres ordinateurs trouvés dans le dossier.
    pub computers: Vec<String>,
    pub sources_received: usize,
    pub categories_received: usize,
    pub sources_sent: usize,
}

/// Fusionne dans la base ce qui a été lu. À la première fusion (`joining`), rien
/// n'est supprimé : ce qui existe ici prime sur une suppression faite ailleurs, et
/// ce qui existe des deux côtés prend la valeur du dossier.
fn merge(
    db: &mut Database,
    device: &str,
    read: Vec<Read>,
    joining: bool,
    now_ms: i64,
) -> Result<Outcome, String> {
    let mut state = State::load(db, device, now_ms)?;
    let before = items::collect(db)?;
    if !joining {
        state.add_local_changes(&before);
        marks::fold(db, device)?;
    }
    let (mut received, mut read_marks) = (Vec::new(), Vec::new());
    let mut contents = Vec::new();
    let seen: BTreeSet<String> = read.iter().map(|r| r.peer.file.clone()).collect();
    for r in read {
        db.save_sync_peer(&r.peer).map_err(text)?;
        received.extend(r.items);
        read_marks.extend(r.marks);
        contents.extend(r.contents.map(|file| (r.peer, file)));
    }
    for gone in db.sync_peers().map_err(text)? {
        if !seen.contains(&gone.file) {
            db.delete_sync_peer(&gone.file).map_err(text)?;
        }
    }
    let changed = state.merge(received, |id| joining && before.contains_key(id));
    if !changed.is_empty() {
        let list: Vec<SyncItem> = changed.iter().map(|id| state.items[id].clone()).collect();
        items::apply(db, &list, &state.items, now_ms / 1000)?;
    }
    if joining {
        // Ce que seul cet ordinateur avait part vers les autres.
        let ours: BTreeMap<Id, LocalItem> = items::collect(db)?
            .into_iter()
            .filter(|(id, _)| state.kept.contains(id) || !state.items.contains_key(id))
            .collect();
        state.add_new(&ours);
    }
    let mut articles = marks::merge(db, read_marks, device, joining, now_ms)?;
    for (mut peer, file) in contents {
        let (added, complete) = contents::add(db, &file, &state.items, now_ms / 1000)?;
        articles += added;
        if !complete {
            // À relire : le fichier principal n'est pas encore arrivé.
            peer.stamp = None;
            db.save_sync_peer(&peer).map_err(text)?;
        }
    }
    let mut after = items::collect(db)?;
    if personal::attach(db, &state.items, &after)? > 0 {
        after = items::collect(db)?;
    }
    state.note_local(&after);
    state.save(db)?;
    // Ce que la fusion vient de changer n'est pas un choix fait ici.
    db.clear_sync_touched().map_err(text)?;
    let items = after != before;
    Ok(Outcome {
        changed: items || articles > 0,
        items,
    })
}

/// Dossier partagé, si la synchronisation est activée.
pub fn folder(db: &Database) -> Result<Option<PathBuf>, String> {
    Ok(db
        .sync_get(SyncKey::Folder)
        .map_err(text)?
        .map(PathBuf::from))
}

/// Un passage : fusionne les fichiers des autres, puis écrit le nôtre s'il a
/// changé. `read_others` à faux : seulement écrire, à la sortie de l'application.
/// Les fichiers sont lus et écrits sans tenir la base.
pub fn pass(
    db: &Mutex<Database>,
    computer: &str,
    now_ms: i64,
    read_others: bool,
) -> Result<Outcome, String> {
    let (folder, known) = {
        let mut db = lock(db);
        let Some(folder) = folder(&db)? else {
            return Ok(Outcome::default());
        };
        // Même si le dossier manque : ces notes ne s'accumulent pas.
        if db.sync_get(SyncKey::Joined).map_err(text)?.is_some()
            && let Some(device) = db.sync_get(SyncKey::Device).map_err(text)?
        {
            db.atomically(|db| marks::fold(db, &device))?;
        }
        (folder, db.sync_peers().map_err(text)?)
    };
    if !folder.is_dir() {
        return Err("dossier partagé introuvable : vérifiez que Google Drive est lancé".to_owned());
    }
    let device = own_device(db, &folder)?;
    let read = if read_others {
        Some(read_peers(&folder, &device, &known)?)
    } else {
        None
    };
    let (outcome, write, contents) = lock(db).atomically(|db| {
        let joining = db.sync_get(SyncKey::Joined).map_err(text)?.is_none();
        let outcome = match read {
            Some(read) => {
                let outcome = merge(db, &device, read, joining, now_ms)?;
                db.sync_set(SyncKey::Joined, "1").map_err(text)?;
                outcome
            }
            // La première fusion ne se fait pas sans avoir lu les autres.
            None if joining => return Ok((Outcome::default(), None, None)),
            None => {
                let mut state = State::load(db, &device, now_ms)?;
                let current = items::collect(db)?;
                state.add_local_changes(&current);
                state.save(db)?;
                marks::fold(db, &device)?;
                Outcome::default()
            }
        };
        let all = db.sync_items().map_err(text)?;
        let write = prepare(db, &all, &folder, &device, computer, now_ms / 1000)?;
        let contents = contents::prepare(db, &all, &folder, &device, computer)?;
        Ok::<_, String>((outcome, write, contents))
    })?;
    if let Some(ToWrite { name, bytes }) = contents
        && let Err(e) = file::write(&folder, &name, &bytes)
    {
        let db = lock(db);
        db.sync_set(SyncKey::OwnContents, "").map_err(text)?;
        db.sync_set(SyncKey::OwnContent, "").map_err(text)?;
        return Err(e);
    }
    if let Some(ToWrite { name, bytes }) = write {
        let written = file::write(&folder, &name, &bytes);
        let db = lock(db);
        match written {
            Ok(()) => {
                let stamp = file::stamp(&folder.join(&name)).unwrap_or_default();
                db.sync_set(SyncKey::OwnStamp, &stamp).map_err(text)?;
            }
            Err(e) => {
                // À réécrire au prochain passage.
                db.sync_set(SyncKey::OwnContent, "").map_err(text)?;
                return Err(e);
            }
        }
    }
    Ok(outcome)
}

/// Montre ce que donnerait la première fusion avec ce dossier ; rien n'est gardé.
pub fn preview(db: &Mutex<Database>, folder: &Path, now_ms: i64) -> Result<SyncPreview, String> {
    let own = lock(db).sync_get(SyncKey::Device).map_err(text)?;
    let read = read_peers(folder, own.as_deref().unwrap_or(""), &[])?;
    // Une fusion pour de vrai, annulée à la fin.
    let mut found = Err("aperçu impossible".to_owned());
    let undone: Result<(), String> = lock(db).atomically(|db| {
        found = preview_in(db, folder, read, now_ms);
        Err("annulé".to_owned())
    });
    drop(undone);
    found
}

fn preview_in(
    db: &mut Database,
    folder: &Path,
    read: Vec<Read>,
    now_ms: i64,
) -> Result<SyncPreview, String> {
    let count = |db: &Database| -> Result<(usize, usize), String> {
        let sources = db.source_ids().map_err(text)?.len();
        Ok((sources, db.list_categories().map_err(text)?.len()))
    };
    let mut computers: Vec<String> = read
        .iter()
        .filter(|r| !is_contents_file(&r.peer.file))
        .map(|r| r.peer.name.clone())
        .collect();
    computers.sort();
    computers.dedup();
    let before = count(db)?;
    db.sync_reset().map_err(text)?;
    let device = db.sync_random_id().map_err(text)?;
    merge(db, &device, read, true, now_ms)?;
    let after = count(db)?;
    let sent = db.sync_items().map_err(text)?;
    Ok(SyncPreview {
        folder: folder.to_string_lossy().into_owned(),
        computers,
        sources_received: after.0.saturating_sub(before.0),
        categories_received: after.1.saturating_sub(before.1),
        sources_sent: sent
            .iter()
            .filter(|i| i.kind == items::SOURCE && !i.deleted && i.device == device)
            .count(),
    })
}

/// Active la synchronisation avec ce dossier ; la fusion se fait au passage qui suit.
pub fn enable(db: &Mutex<Database>, folder: &Path) -> Result<(), String> {
    let folder = folder
        .to_str()
        .ok_or("le chemin de ce dossier n'est pas lisible")?;
    lock(db).atomically(|db| {
        let hashes = db.sync_get(SyncKey::OwnHashes).map_err(text)?;
        db.sync_reset().map_err(text)?;
        // Notre ancien fichier, s'il est encore là, reste le nôtre.
        db.sync_set(SyncKey::OwnHashes, hashes.as_deref().unwrap_or(""))
            .map_err(text)?;
        db.sync_set(SyncKey::Folder, folder).map_err(text)
    })
}

/// Arrête la synchronisation. Rien n'est supprimé, ni ici ni dans le dossier.
pub fn disable(db: &Mutex<Database>) -> Result<(), String> {
    lock(db).atomically(|db| {
        let hashes = db.sync_get(SyncKey::OwnHashes).map_err(text)?;
        db.sync_reset().map_err(text)?;
        db.sync_set(SyncKey::OwnHashes, hashes.as_deref().unwrap_or(""))
            .map_err(text)
    })
}

#[cfg(test)]
mod marks_tests;
#[cfg(test)]
mod personal_tests;
#[cfg(test)]
mod tests;
