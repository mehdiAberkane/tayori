//! Apparence de la fenêtre : thème, clair ou sombre, liste compacte.

use serde::{Deserialize, Serialize};

use super::{Database, DbResult};

/// Clair, sombre, ou celui du système.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Dark,
    Light,
}

impl ThemeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    /// Une valeur inconnue suit le système.
    pub fn parse(value: &str) -> Self {
        match value {
            "dark" => Self::Dark,
            "light" => Self::Light,
            _ => Self::System,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Appearance {
    /// Identifiant du thème. Leur liste est dans la fenêtre, qui affiche le
    /// thème de base à la place d'un inconnu.
    pub palette: String,
    pub mode: ThemeMode,
    pub compact: bool,
}

const BASE: &str = "base";
const MAX_PALETTE_LEN: usize = 20;

impl Appearance {
    /// Un identifiant qui n'en est pas un devient celui du thème de base.
    pub fn new(palette: &str, mode: ThemeMode, compact: bool) -> Self {
        let valid = (1..=MAX_PALETTE_LEN).contains(&palette.len())
            && palette.bytes().all(|b| b.is_ascii_lowercase());
        Self {
            palette: if valid { palette } else { BASE }.to_owned(),
            mode,
            compact,
        }
    }
}

const KEY_PALETTE: &str = "appearance_palette";
const KEY_MODE: &str = "appearance_mode";
const KEY_COMPACT: &str = "appearance_compact";

impl Database {
    pub fn appearance(&self) -> DbResult<Appearance> {
        Ok(Appearance::new(
            self.setting(KEY_PALETTE)?.as_deref().unwrap_or(BASE),
            ThemeMode::parse(self.setting(KEY_MODE)?.as_deref().unwrap_or_default()),
            self.setting(KEY_COMPACT)?.as_deref() == Some("1"),
        ))
    }

    pub fn save_appearance(&self, appearance: &Appearance) -> DbResult<()> {
        self.set_setting(KEY_PALETTE, &appearance.palette)?;
        self.set_setting(KEY_MODE, appearance.mode.as_str())?;
        self.set_setting(KEY_COMPACT, if appearance.compact { "1" } else { "0" })
    }
}
