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
    /// Intensité de l'image de fond, en pourcentage de ce que le thème permet
    /// sans gêner la lecture.
    pub image_strength: u8,
}

const BASE: &str = "base";
const MAX_PALETTE_LEN: usize = 20;
pub const FULL_STRENGTH: u8 = 100;
const MIN_STRENGTH: u8 = 10;

impl Appearance {
    /// Un identifiant qui n'en est pas un devient celui du thème de base.
    pub fn new(palette: &str, mode: ThemeMode, compact: bool, image_strength: u8) -> Self {
        let valid = (1..=MAX_PALETTE_LEN).contains(&palette.len())
            && palette.bytes().all(|b| b.is_ascii_lowercase());
        Self {
            palette: if valid { palette } else { BASE }.to_owned(),
            mode,
            compact,
            image_strength: image_strength.clamp(MIN_STRENGTH, FULL_STRENGTH),
        }
    }
}

const KEY_PALETTE: &str = "appearance_palette";
const KEY_MODE: &str = "appearance_mode";
const KEY_COMPACT: &str = "appearance_compact";
const KEY_STRENGTH: &str = "appearance_image_strength";
const KEY_IMAGE: &str = "appearance_image";

impl Database {
    pub fn appearance(&self) -> DbResult<Appearance> {
        Ok(Appearance::new(
            self.setting(KEY_PALETTE)?.as_deref().unwrap_or(BASE),
            ThemeMode::parse(self.setting(KEY_MODE)?.as_deref().unwrap_or_default()),
            self.setting(KEY_COMPACT)?.as_deref() == Some("1"),
            self.setting(KEY_STRENGTH)?
                .and_then(|v| v.parse().ok())
                .unwrap_or(FULL_STRENGTH),
        ))
    }

    pub fn save_appearance(&self, appearance: &Appearance) -> DbResult<()> {
        self.set_setting(KEY_PALETTE, &appearance.palette)?;
        self.set_setting(KEY_MODE, appearance.mode.as_str())?;
        self.set_setting(KEY_COMPACT, if appearance.compact { "1" } else { "0" })?;
        self.set_setting(KEY_STRENGTH, &appearance.image_strength.to_string())
    }

    /// Image de fond, en adresse `data:`. Propre à ce PC : elle n'est pas dans
    /// la sauvegarde, dont elle ferait l'essentiel du poids.
    pub fn background(&self) -> DbResult<Option<String>> {
        Ok(self.setting(KEY_IMAGE)?.filter(|image| !image.is_empty()))
    }

    /// `image` a été vérifiée par `background::check_kept` ; `None` l'enlève.
    pub fn save_background(&self, image: Option<&str>) -> DbResult<()> {
        self.set_setting(KEY_IMAGE, image.unwrap_or_default())
    }
}
