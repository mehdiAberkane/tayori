//! Fichiers du dossier partagé. Chaque ordinateur n'écrit que le sien ; ceux des
//! autres sont lus comme n'importe quel fichier non fiable : taille et nombre
//! bornés, aucun lien suivi.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::contents::{ContentsFile, MAX_CONTENTS_BYTES};
use super::items::KINDS;
use super::marks::FeedMarks;
use crate::transfer::{bounded, read_capped};

pub const FORMAT: &str = "tayori-sync";
/// À augmenter seulement si une version plus ancienne ne doit plus lire le
/// fichier : elle ignore déjà les types et les champs qu'elle ne connaît pas.
pub const VERSION: u32 = 1;
const PREFIX: &str = "tayori-sync-";
const CONTENTS_PREFIX: &str = "tayori-contenus-";
const SUFFIX: &str = ".json";
/// Taille d'un fichier et nombre d'ordinateurs.
pub const MAX_FILE_BYTES: usize = 30 * 1024 * 1024;
pub const MAX_FILES: usize = 100;
pub const MAX_ITEMS: usize = 40_000;
/// Clé et valeur d'un élément.
pub const MAX_KEY_BYTES: usize = 4096;
pub const MAX_VALUE_BYTES: usize = 64 * 1024;
const MAX_NAME_CHARS: usize = 60;
/// Fin de l'an 2100, en millisecondes : au-delà, l'horloge est fausse.
pub const MAX_CLOCK: i64 = 4_133_980_800_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileItem {
    pub kind: String,
    pub key: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    pub clock: i64,
    pub device: String,
    #[serde(default)]
    pub value: Map<String, Value>,
}

impl FileItem {
    pub fn is_valid(&self) -> bool {
        (1..=MAX_CLOCK).contains(&self.clock)
            && is_device_id(&self.device)
            && !self.key.is_empty()
            && self.key.len() <= MAX_KEY_BYTES
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncFile {
    pub format: String,
    pub version: u32,
    pub device: String,
    /// Nom de l'ordinateur, pour l'affichage.
    pub name: String,
    /// Secondes Unix.
    pub written_at: i64,
    #[serde(deserialize_with = "bounded::vec::<_, _, MAX_ITEMS>")]
    pub items: Vec<FileItem>,
    /// Articles lus, gardés et avis suivis, par source.
    #[serde(default, deserialize_with = "bounded::vec::<_, _, MAX_ITEMS>")]
    pub articles: Vec<FeedMarks>,
}

/// Le peu qu'on lit d'abord : un format plus récent peut avoir changé le reste.
#[derive(Deserialize)]
struct Header {
    format: String,
    version: u32,
    #[serde(default)]
    name: String,
}

pub fn is_device_id(id: &str) -> bool {
    id.len() == 16
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn file_name(device: &str) -> String {
    format!("{PREFIX}{device}{SUFFIX}")
}

/// Second fichier d'un ordinateur (voir `contents`).
pub fn contents_name(device: &str) -> String {
    format!("{CONTENTS_PREFIX}{device}{SUFFIX}")
}

pub fn is_contents_file(name: &str) -> bool {
    name.starts_with(CONTENTS_PREFIX)
}

/// Nom d'ordinateur : une ligne de texte brut, courte.
pub fn clean_name(raw: &str) -> String {
    let name: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_NAME_CHARS)
        .collect();
    let name = name.trim();
    if name.is_empty() {
        "Ordinateur sans nom".to_owned()
    } else {
        name.to_owned()
    }
}

/// Taille et date d'un fichier : s'il n'a pas changé, il n'est pas relu.
pub fn stamp(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path)
        .ok()
        .filter(fs::Metadata::is_file)?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    // Le nombre de types connus en fait partie : une version de Tayori qui en
    // partage de nouveaux relit tout.
    Some(format!("{}:{}:{modified}", KINDS.len(), meta.len()))
}

/// Fichiers de synchronisation du dossier, dans l'ordre de leur nom. Les copies
/// que Drive fait en cas de conflit (« … (1).json ») en font partie : les fusionner
/// ne fait jamais de mal.
pub fn list(folder: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let entries = fs::read_dir(folder).map_err(|_| {
        "dossier partagé introuvable : vérifiez que Google Drive est lancé".to_owned()
    })?;
    let mut files: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let ours =
                (name.starts_with(PREFIX) || is_contents_file(&name)) && name.ends_with(SUFFIX);
            // `file_type` ne suit pas les liens : un lien n'est pas un fichier.
            let plain = entry.file_type().is_ok_and(|t| t.is_file());
            (ours && plain).then(|| (name, entry.path()))
        })
        .collect();
    files.sort();
    files.truncate(MAX_FILES);
    Ok(files)
}

/// Lit le fichier d'un autre ordinateur. L'erreur est destinée à l'utilisateur,
/// avec le nom de l'ordinateur s'il est lisible.
pub fn read(path: &Path) -> Result<SyncFile, (Option<String>, String)> {
    let mut file: SyncFile = read_as(path, MAX_FILE_BYTES)?;
    file.name = clean_name(&file.name);
    file.items.retain(FileItem::is_valid);
    Ok(file)
}

/// Lit le second fichier d'un autre ordinateur.
pub fn read_contents(path: &Path) -> Result<ContentsFile, (Option<String>, String)> {
    let mut file: ContentsFile = read_as(path, MAX_CONTENTS_BYTES)?;
    file.name = clean_name(&file.name);
    Ok(file)
}

fn read_as<T: DeserializeOwned>(path: &Path, max: usize) -> Result<T, (Option<String>, String)> {
    let bytes = read_capped(path, max).map_err(|e| (None, e))?;
    let broken = "fichier incomplet ou illisible : nouvel essai au prochain passage";
    let header: Header = serde_json::from_slice(&bytes).map_err(|_| (None, broken.to_owned()))?;
    let name = Some(clean_name(&header.name));
    if header.format != FORMAT {
        return Err((name, "ce n'est pas un fichier de Tayori".to_owned()));
    }
    if header.version > VERSION {
        return Err((
            name,
            "écrit par une version plus récente de Tayori : mettez cet ordinateur à jour"
                .to_owned(),
        ));
    }
    serde_json::from_slice(&bytes).map_err(|e| {
        let message = bounded::message(&e);
        let text = if message.starts_with(bounded::TOO_MANY) {
            message
        } else {
            broken.to_owned()
        };
        (name, text)
    })
}

/// Écrit d'un bloc : un autre ordinateur ne voit jamais un fichier à moitié fait.
pub fn write(folder: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("écriture impossible dans le dossier partagé : {e}");
    let target = folder.join(name);
    let temporary = folder.join(format!(".{name}.tmp"));
    // `create_new` : ni un ancien reste, ni un lien posé là n'est suivi.
    let _ = fs::remove_file(&temporary);
    let result = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&temporary, &target));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(failed)
}
