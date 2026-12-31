//! Réglages et état de planification des sources.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::kinds::SourceKind;
use crate::refresh::schedule::MIN_INTERVAL_MINUTES;

use super::{Database, DbResult};

/// Réglages de l'application, avec leurs valeurs par défaut.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// Intervalle d'actualisation par défaut, en minutes.
    pub refresh_interval_minutes: u32,
    /// Durée de conservation des articles lus, en jours ; 0 : pour toujours.
    pub keep_read_days: u32,
    /// Charger les images des articles à l'ouverture. Coupé par défaut : les
    /// demander dit aux sites qui lit et quand ; un bouton du lecteur les charge.
    pub load_images: bool,
    /// Se présenter aux sites sous un nom générique au lieu de « Tayori ».
    pub generic_user_agent: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            refresh_interval_minutes: 30,
            keep_read_days: 30,
            load_images: false,
            generic_user_agent: false,
        }
    }
}

/// Qui écrit les résumés d'articles.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AiProvider {
    /// Par défaut : rien n'est envoyé à un modèle.
    #[default]
    Off,
    /// Modèle local : l'article ne quitte pas ce PC.
    Ollama,
    /// API Claude : le texte de l'article part chez Anthropic.
    Claude,
}

impl AiProvider {
    pub(super) fn as_db(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Ollama => "ollama",
            Self::Claude => "claude",
        }
    }

    pub(super) fn from_db(value: Option<&str>) -> Self {
        match value {
            Some("ollama") => Self::Ollama,
            Some("claude") => Self::Claude,
            _ => Self::Off,
        }
    }
}

/// Réglages des résumés. Propres à ce PC, donc absents de la sauvegarde.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSettings {
    pub provider: AiProvider,
    pub ollama_model: String,
    /// Une clé est rangée dans le coffre du système (la clé n'est jamais ici).
    pub has_claude_key: bool,
}

impl AiSettings {
    /// Le modèle à utiliser, s'il est prêt à servir.
    pub fn ready(&self) -> Option<AiProvider> {
        match self.provider {
            AiProvider::Ollama if !self.ollama_model.is_empty() => Some(AiProvider::Ollama),
            AiProvider::Claude if self.has_claude_key => Some(AiProvider::Claude),
            _ => None,
        }
    }
}

const KEY_AI_PROVIDER: &str = "ai_provider";
const KEY_OLLAMA_MODEL: &str = "ollama_model";
const KEY_HAS_CLAUDE_KEY: &str = "has_claude_key";
const KEY_INTERVAL: &str = "refresh_interval_minutes";
const KEY_KEEP_READ: &str = "keep_read_days";
const KEY_LOAD_IMAGES: &str = "load_images";
const KEY_GENERIC_USER_AGENT: &str = "generic_user_agent";
/// Notes internes, absentes de la sauvegarde.
const KEY_WINDOW_AFTER_UPDATE: &str = "window_after_update";
const KEY_AUTOSTART_UPGRADED: &str = "autostart_minimized";
const KEY_WINDOW_PLACE: &str = "window_place";

/// Ce qu'il faut à la planification pour une source.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScheduleState {
    pub source_id: i64,
    pub last_fetched_at: Option<i64>,
    /// Intervalle propre à la source, en minutes ; sinon celui des réglages.
    pub interval_minutes: Option<u32>,
    pub consecutive_failures: u32,
    pub retry_after_until: Option<i64>,
    /// Intervalle minimal de ce type de source, en minutes.
    pub min_interval_minutes: u32,
}

fn to_u32(value: Option<i64>) -> Option<u32> {
    value.and_then(|v| u32::try_from(v).ok())
}

impl Database {
    pub(super) fn setting(&self, key: &str) -> DbResult<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT value FROM settings WHERE key = ?1")?
            .query_row(params![key], |row| row.get(0))
            .optional()?)
    }

    pub(super) fn set_setting(&self, key: &str, value: &str) -> DbResult<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            )?
            .execute(params![key, value])?;
        Ok(())
    }

    /// Réglages enregistrés ; une valeur absente ou illisible prend sa valeur
    /// par défaut.
    pub fn settings(&self) -> DbResult<Settings> {
        let defaults = Settings::default();
        let read = |key: &str, default: u32| -> DbResult<u32> {
            Ok(self
                .setting(key)?
                .and_then(|v| v.parse().ok())
                .unwrap_or(default))
        };
        Ok(Settings {
            refresh_interval_minutes: read(KEY_INTERVAL, defaults.refresh_interval_minutes)?,
            keep_read_days: read(KEY_KEEP_READ, defaults.keep_read_days)?,
            load_images: self
                .setting(KEY_LOAD_IMAGES)?
                .map_or(defaults.load_images, |v| v != "0"),
            generic_user_agent: self
                .setting(KEY_GENERIC_USER_AGENT)?
                .map_or(defaults.generic_user_agent, |v| v != "0"),
        })
    }

    /// Enregistre les réglages (déjà validés par l'appelant).
    pub fn save_settings(&self, settings: &Settings) -> DbResult<()> {
        self.set_setting(KEY_INTERVAL, &settings.refresh_interval_minutes.to_string())?;
        self.set_setting(KEY_KEEP_READ, &settings.keep_read_days.to_string())?;
        self.set_setting(
            KEY_LOAD_IMAGES,
            if settings.load_images { "1" } else { "0" },
        )?;
        self.set_setting(
            KEY_GENERIC_USER_AGENT,
            if settings.generic_user_agent {
                "1"
            } else {
                "0"
            },
        )?;
        Ok(())
    }

    pub fn ai_settings(&self) -> DbResult<AiSettings> {
        Ok(AiSettings {
            provider: AiProvider::from_db(self.setting(KEY_AI_PROVIDER)?.as_deref()),
            ollama_model: self.setting(KEY_OLLAMA_MODEL)?.unwrap_or_default(),
            has_claude_key: self.setting(KEY_HAS_CLAUDE_KEY)?.as_deref() == Some("1"),
        })
    }

    pub fn save_ai_settings(&self, provider: AiProvider, ollama_model: &str) -> DbResult<()> {
        self.set_setting(KEY_AI_PROVIDER, provider.as_db())?;
        self.set_setting(KEY_OLLAMA_MODEL, ollama_model)
    }

    /// Note qu'une clé Claude est, ou n'est plus, dans le coffre du système.
    pub fn set_has_claude_key(&self, present: bool) -> DbResult<()> {
        self.set_setting(KEY_HAS_CLAUDE_KEY, if present { "1" } else { "0" })
    }

    /// Une mise à jour part de la fenêtre : elle se rouvrira au redémarrage.
    pub fn set_window_after_update(&self, open: bool) -> DbResult<()> {
        self.set_setting(KEY_WINDOW_AFTER_UPDATE, if open { "1" } else { "0" })
    }

    /// Lit la demande ci-dessus, et l'efface : elle ne sert qu'une fois.
    pub fn take_window_after_update(&self) -> DbResult<bool> {
        let open = self.setting(KEY_WINDOW_AFTER_UPDATE)?.as_deref() == Some("1");
        if open {
            self.set_window_after_update(false)?;
        }
        Ok(open)
    }

    /// Place de la fenêtre à sa dernière fermeture (`window::place`).
    pub fn window_place(&self) -> DbResult<Option<String>> {
        self.setting(KEY_WINDOW_PLACE)
    }

    pub fn save_window_place(&self, place: &str) -> DbResult<()> {
        self.set_setting(KEY_WINDOW_PLACE, place)
    }

    /// Le lancement automatique a-t-il déjà été réécrit pour démarrer sans fenêtre ?
    pub fn autostart_upgraded(&self) -> DbResult<bool> {
        Ok(self.setting(KEY_AUTOSTART_UPGRADED)?.is_some())
    }

    pub fn set_autostart_upgraded(&self) -> DbResult<()> {
        self.set_setting(KEY_AUTOSTART_UPGRADED, "1")
    }

    /// Intervalle propre à une source (`None` : celui des réglages).
    pub fn set_source_interval(&self, source_id: i64, minutes: Option<u32>) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("UPDATE sources SET refresh_interval_minutes = ?2 WHERE id = ?1")?
            .execute(params![source_id, minutes])?;
        Ok(n > 0)
    }

    /// État de planification de toutes les sources.
    pub fn schedule_states(&self) -> DbResult<Vec<ScheduleState>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, last_fetched_at, refresh_interval_minutes, consecutive_failures,
                    retry_after_until, kind, link_selector, feed_url
             FROM sources ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            let kind = SourceKind::from_db(
                &row.get::<_, String>(5)?,
                row.get::<_, Option<String>>(6)?.as_deref(),
                &row.get::<_, String>(7)?,
            );
            Ok(ScheduleState {
                source_id: row.get(0)?,
                last_fetched_at: row.get(1)?,
                interval_minutes: to_u32(row.get(2)?),
                consecutive_failures: to_u32(row.get(3)?).unwrap_or(0),
                retry_after_until: row.get(4)?,
                min_interval_minutes: kind
                    .map_or(MIN_INTERVAL_MINUTES, |k| k.min_interval_minutes()),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}
