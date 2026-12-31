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

mod file;
mod items;
mod marks;
pub mod service;
mod state;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::Serialize;

use crate::db::{Database, DbError, SyncItem, SyncKey, SyncPeer};
use crate::fingerprint::fnv1a;
pub use file::is_kept_file;
use file::{FileItem, SyncFile};
use items::{Id, LocalItem};
use marks::{FeedMarks, KeptRecord};
use state::{State, as_map};

/// Traces de suppression gardées par type : une source supprimée ne revient pas
/// d'un ordinateur resté longtemps éteint.
const MAX_DELETIONS: usize = 5_000;
/// Notre fichier est réécrit au moins une fois par jour, pour que les autres
/// voient que cet ordinateur vit encore.
const ALIVE_EVERY_SECS: i64 = 24 * 3600;

fn text(e: DbError) -> String {
    e.to_string()
}

fn lock(db: &Mutex<Database>) -> MutexGuard<'_, Database> {
    db.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Fichier d'un autre ordinateur, lu avant de prendre la base.
struct Read {
    peer: SyncPeer,
    items: Vec<FileItem>,
    marks: Vec<FeedMarks>,
    kept: Vec<KeptRecord>,
}

impl Read {
    fn empty(peer: SyncPeer) -> Self {
        Self {
            peer,
            items: Vec::new(),
            marks: Vec::new(),
            kept: Vec::new(),
        }
    }
}

/// Ce qu'un passage a changé dans la base.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Outcome {
    pub changed: bool,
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

/// Lit les fichiers des autres, sauf ceux qui n'ont pas changé depuis `known`.
fn read_peers(folder: &Path, device: &str, known: &[SyncPeer]) -> Result<Vec<Read>, String> {
    let own = [file::file_name(device), file::kept_name(device)];
    let mut found = Vec::new();
    for (name, path) in file::list(folder)? {
        if own.contains(&name) {
            continue;
        }
        let stamp = file::stamp(&path);
        let before = known.iter().find(|p| p.file == name);
        if let Some(before) = before
            && stamp.is_some()
            && before.stamp == stamp
        {
            found.push(Read::empty(before.clone()));
            continue;
        }
        let peer = |name_: String, written_at: Option<i64>| SyncPeer {
            file: name.clone(),
            name: name_,
            written_at,
            stamp: stamp.clone(),
            error: None,
        };
        let read = if file::is_kept_file(&name) {
            file::read_kept(&path).map(|file| Read {
                marks: marks::of_kept(&file.articles, &file.device),
                kept: file.articles,
                ..Read::empty(peer(file.name, None))
            })
        } else {
            file::read(&path).map(|file| Read {
                items: file.items,
                marks: file.articles,
                ..Read::empty(peer(file.name, Some(file.written_at)))
            })
        };
        found.push(read.unwrap_or_else(|(computer, error)| {
            // Sans `stamp`, il sera relu au prochain passage.
            Read::empty(SyncPeer {
                name: computer
                    .or_else(|| before.map(|p| p.name.clone()))
                    .unwrap_or_else(|| file::clean_name("")),
                written_at: before.and_then(|p| p.written_at),
                stamp: None,
                error: Some(error),
                file: name.clone(),
            })
        }));
    }
    Ok(found)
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
    let mut kept = Vec::new();
    let seen: BTreeSet<String> = read.iter().map(|r| r.peer.file.clone()).collect();
    for r in read {
        db.save_sync_peer(&r.peer).map_err(text)?;
        received.extend(r.items);
        read_marks.extend(r.marks);
        if !r.kept.is_empty() {
            kept.push((r.peer, r.kept));
        }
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
    let mut after = items::collect(db)?;
    if joining {
        // Ce que seul cet ordinateur avait part vers les autres.
        let ours: BTreeMap<Id, LocalItem> = after
            .iter()
            .filter(|(id, _)| state.kept.contains(*id) || !state.items.contains_key(*id))
            .map(|(id, item)| (id.clone(), item.clone()))
            .collect();
        state.add_new(&ours);
        after = items::collect(db)?;
    }
    state.note_local(&after);
    state.save(db)?;
    let mut articles = marks::merge(db, read_marks, device, joining, now_ms)?;
    for (mut peer, records) in kept {
        let (added, complete) = marks::add_kept(db, &records, now_ms / 1000)?;
        articles += added;
        if !complete {
            // À relire : une de ses sources n'est pas encore arrivée.
            peer.stamp = None;
            db.save_sync_peer(&peer).map_err(text)?;
        }
    }
    // Ce que la fusion vient de changer n'est pas un choix fait ici.
    db.clear_sync_touched().map_err(text)?;
    Ok(Outcome {
        changed: after != before || articles > 0,
    })
}

/// Le contenu de notre fichier, s'il faut l'écrire.
struct ToWrite {
    name: String,
    bytes: Vec<u8>,
}

/// Prépare notre fichier : tout l'état commun connu. `None` s'il est à jour.
fn prepare(
    db: &Database,
    folder: &Path,
    device: &str,
    computer: &str,
    now: i64,
) -> Result<Option<ToWrite>, String> {
    let items: Vec<FileItem> = db
        .sync_items()
        .map_err(text)?
        .into_iter()
        .map(|i| FileItem {
            value: as_map(&i.value),
            kind: i.kind,
            key: i.key,
            deleted: i.deleted,
            clock: i.clock,
            device: i.device,
        })
        .collect();
    let name = file::file_name(device);
    let articles = marks::collect(db)?;
    let content = serde_json::to_vec(&(&items, &articles)).map_err(|e| e.to_string())?;
    let hash = fnv1a([computer.as_bytes(), &content]);
    let written_at = db
        .sync_get(SyncKey::OwnWrittenAt)
        .map_err(text)?
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    // Une horloge qui recule ne bloque rien.
    let alive = written_at <= now && now - written_at < ALIVE_EVERY_SECS;
    if alive
        && db.sync_get(SyncKey::OwnContent).map_err(text)?.as_ref() == Some(&hash)
        && folder.join(&name).is_file()
    {
        return Ok(None);
    }
    let bytes = serde_json::to_vec(&SyncFile {
        format: file::FORMAT.to_owned(),
        version: file::VERSION,
        device: device.to_owned(),
        name: file::clean_name(computer),
        written_at: now,
        items,
        articles,
    })
    .map_err(|e| e.to_string())?;
    if bytes.len() > file::MAX_FILE_BYTES {
        return Err("trop de données à partager : le fichier serait trop gros".to_owned());
    }
    // Notées avant d'écrire : une coupure juste après l'écriture ne fait pas
    // prendre notre fichier pour celui d'un autre.
    let old = db.sync_get(SyncKey::OwnHashes).map_err(text)?;
    let old = old.as_deref().and_then(|h| h.split(' ').next());
    let hashes = format!("{} {}", fnv1a([&bytes[..]]), old.unwrap_or_default());
    db.sync_set(SyncKey::OwnHashes, hashes.trim())
        .map_err(text)?;
    db.sync_set(SyncKey::OwnContent, &hash).map_err(text)?;
    db.sync_set(SyncKey::OwnWrittenAt, &now.to_string())
        .map_err(text)?;
    Ok(Some(ToWrite { name, bytes }))
}

/// Notre fichier est-il bien celui que nous avons écrit ? Sinon, un autre
/// ordinateur se sert du même identifiant (base copiée d'un PC à l'autre).
fn is_ours(folder: &Path, name: &str, hashes: Option<&str>, stamp: Option<&str>) -> bool {
    let path = folder.join(name);
    let Some(now) = file::stamp(&path) else {
        return true;
    };
    if stamp == Some(now.as_str()) {
        return true;
    }
    let Ok(bytes) = crate::transfer::read_capped(&path, file::MAX_FILE_BYTES) else {
        return false;
    };
    let hash = fnv1a([&bytes[..]]);
    hashes.is_some_and(|h| h.split(' ').any(|h| h == hash))
}

/// Notre identifiant, changé si un autre ordinateur l'emploie aussi : l'ancien
/// fichier est alors lu comme celui d'un autre.
fn own_device(db: &Mutex<Database>, folder: &Path) -> Result<String, String> {
    let (device, hashes, stamp) = {
        let db = lock(db);
        (
            db.sync_get(SyncKey::Device).map_err(text)?,
            db.sync_get(SyncKey::OwnHashes).map_err(text)?,
            db.sync_get(SyncKey::OwnStamp).map_err(text)?,
        )
    };
    if let Some(device) = device.filter(|d| file::is_device_id(d))
        && is_ours(
            folder,
            &file::file_name(&device),
            hashes.as_deref(),
            stamp.as_deref(),
        )
    {
        return Ok(device);
    }
    let db = lock(db);
    let device = db.sync_random_id().map_err(text)?;
    db.sync_set(SyncKey::Device, &device).map_err(text)?;
    Ok(device)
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
    let (outcome, write, kept) = lock(db).atomically(|db| {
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
        let write = prepare(db, &folder, &device, computer, now_ms / 1000)?;
        let kept = marks::prepare_kept(db, &folder, &device, computer)?;
        Ok::<_, String>((outcome, write, kept))
    })?;
    if let Some(ToWrite { name, bytes }) = kept
        && let Err(e) = file::write(&folder, &name, &bytes)
    {
        let db = lock(db);
        db.sync_set(SyncKey::KeptContent, "").map_err(text)?;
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
        .filter(|r| !is_kept_file(&r.peer.file))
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
mod tests;
