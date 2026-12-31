//! Notre propre fichier, et l'identifiant sous lequel nous l'écrivons.

use std::path::Path;
use std::sync::Mutex;

use super::file::{self, FileItem, SyncFile};
use super::state::as_map;
use super::{lock, marks, text};
use crate::db::{Database, SyncItem, SyncKey};
use crate::fingerprint::fnv1a;

/// Notre fichier est réécrit au moins une fois par jour, pour que les autres
/// voient que cet ordinateur vit encore.
const ALIVE_EVERY_SECS: i64 = 24 * 3600;

/// Le contenu de notre fichier, s'il faut l'écrire.
pub struct ToWrite {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// Prépare notre fichier : tout l'état commun connu. `None` s'il est à jour.
pub fn prepare(
    db: &Database,
    all: &[SyncItem],
    folder: &Path,
    device: &str,
    computer: &str,
    now: i64,
) -> Result<Option<ToWrite>, String> {
    let items: Vec<FileItem> = all
        .iter()
        .map(|i| FileItem {
            value: as_map(&i.value),
            kind: i.kind.clone(),
            key: i.key.clone(),
            deleted: i.deleted,
            clock: i.clock,
            device: i.device.clone(),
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
pub fn own_device(db: &Mutex<Database>, folder: &Path) -> Result<String, String> {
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
