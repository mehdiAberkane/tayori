//! Lecture des fichiers des autres ordinateurs.

use std::path::Path;

use super::contents::ContentsFile;
use super::file::{self, FileItem};
use super::marks::FeedMarks;
use crate::db::SyncPeer;

/// Fichier d'un autre ordinateur, lu avant de prendre la base.
pub struct Read {
    pub peer: SyncPeer,
    pub items: Vec<FileItem>,
    pub marks: Vec<FeedMarks>,
    /// Second fichier : tout ce qu'il contient.
    pub contents: Option<ContentsFile>,
}

impl Read {
    fn empty(peer: SyncPeer) -> Self {
        Self {
            peer,
            items: Vec::new(),
            marks: Vec::new(),
            contents: None,
        }
    }

    fn with_contents(self, file: ContentsFile) -> Self {
        Self {
            contents: Some(file),
            ..self
        }
    }
}

/// Lit les fichiers des autres, sauf ceux qui n'ont pas changé depuis `known`.
pub fn read_peers(folder: &Path, device: &str, known: &[SyncPeer]) -> Result<Vec<Read>, String> {
    let own = [file::file_name(device), file::contents_name(device)];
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
        let read = if file::is_contents_file(&name) {
            file::read_contents(&path).map(|file| {
                Read {
                    marks: file.marks(),
                    ..Read::empty(peer(file.name.clone(), None))
                }
                .with_contents(file)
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
