//! Clé Claude, dans le coffre du système (Gestionnaire d'identification de
//! Windows, trousseau de macOS) : jamais dans la base, la sauvegarde ni la fenêtre.

use keyring::{Entry, Error};

const SERVICE: &str = "com.tayori.app";
const ACCOUNT: &str = "claude-api-key";
const MAX_KEY_CHARS: usize = 300;

fn entry() -> Result<Entry, String> {
    Entry::new(SERVICE, ACCOUNT).map_err(|_| "le coffre du système est indisponible".to_owned())
}

/// Vérifie la forme d'une clé saisie ; le message ne la répète jamais.
pub fn validate(raw: &str) -> Result<&str, String> {
    let key = raw.trim();
    let well_formed = key.starts_with("sk-ant-")
        && key.len() <= MAX_KEY_CHARS
        && key.bytes().all(|b| b.is_ascii_graphic());
    if !well_formed {
        return Err("ce n'est pas une clé Claude : elle commence par « sk-ant- »".to_owned());
    }
    if key.starts_with("sk-ant-admin") {
        return Err("clé d'administration refusée : créez une clé d'API ordinaire".to_owned());
    }
    Ok(key)
}

pub fn store(key: &str) -> Result<(), String> {
    entry()?
        .set_password(key)
        .map_err(|_| "le coffre du système a refusé la clé".to_owned())
}

pub fn read() -> Result<Option<String>, String> {
    match entry()?.get_password() {
        Ok(key) => Ok(Some(key)),
        Err(Error::NoEntry) => Ok(None),
        Err(_) => Err("le coffre du système n'a pas donné la clé".to_owned()),
    }
}

pub fn delete() -> Result<(), String> {
    match entry()?.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(_) => Err("le coffre du système n'a pas supprimé la clé".to_owned()),
    }
}
