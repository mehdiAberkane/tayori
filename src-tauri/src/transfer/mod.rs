//! Import / export OPML et sauvegarde complète. Tout ce qui vient d'un
//! fichier est validé comme une saisie : adresses (http(s), pas d'adresse
//! interne), noms, couleurs, réglages bornés.

pub mod backup;
pub mod bounded;
pub mod import;
pub mod opml;
pub mod restore;

use std::io::Read;
use std::path::Path;

pub use backup::{Backup, MAX_BACKUP_BYTES, build_backup, parse_backup};
pub use import::{ImportPreview, ImportResult, apply_import, export_opml, preview_import};
pub use restore::{RestorePreview, RestoreResult, apply_restore, preview_restore};

/// Lit un fichier choisi par l'utilisateur, sans dépasser `max` octets.
pub fn read_capped(path: &Path, max: usize) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("lecture impossible : {e}"))?;
    let mut bytes = Vec::new();
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("lecture impossible : {e}"))?;
    if bytes.len() > max {
        return Err(format!(
            "fichier trop gros (plus de {} Mio)",
            max / 1024 / 1024
        ));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests;
