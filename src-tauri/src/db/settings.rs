//! Réglages, état de planification des sources et nettoyage des articles lus.

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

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
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            refresh_interval_minutes: 30,
            keep_read_days: 30,
            load_images: false,
        }
    }
}

const KEY_INTERVAL: &str = "refresh_interval_minutes";
const KEY_KEEP_READ: &str = "keep_read_days";
const KEY_LOAD_IMAGES: &str = "load_images";

/// Ce qu'il faut à la planification pour une source.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScheduleState {
    pub source_id: i64,
    pub last_fetched_at: Option<i64>,
    /// Intervalle propre à la source, en minutes ; sinon celui des réglages.
    pub interval_minutes: Option<u32>,
    pub consecutive_failures: u32,
    pub retry_after_until: Option<i64>,
    /// Page web suivie : actualisée moins souvent qu'un flux.
    pub is_page: bool,
}

fn to_u32(value: Option<i64>) -> Option<u32> {
    value.and_then(|v| u32::try_from(v).ok())
}

impl Database {
    fn setting(&self, key: &str) -> DbResult<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT value FROM settings WHERE key = ?1")?
            .query_row(params![key], |row| row.get(0))
            .optional()?)
    }

    fn set_setting(&self, key: &str, value: &str) -> DbResult<()> {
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
        Ok(())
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
                    retry_after_until, kind = 'page'
             FROM sources ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(ScheduleState {
                source_id: row.get(0)?,
                last_fetched_at: row.get(1)?,
                interval_minutes: to_u32(row.get(2)?),
                consecutive_failures: to_u32(row.get(3)?).unwrap_or(0),
                retry_after_until: row.get(4)?,
                is_page: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Supprime les articles lus reçus avant `before`, jamais ceux gardés « à
    /// lire plus tard ». Leur clé est gardée pour qu'un article encore présent
    /// dans le flux ne revienne pas comme nouveau ; ces traces sont oubliées
    /// après `forget_before`.
    pub fn purge_read_articles(
        &mut self,
        before: i64,
        now: i64,
        forget_before: i64,
    ) -> DbResult<u64> {
        let tx = self.conn.transaction()?;
        tx.prepare_cached(
            "INSERT OR IGNORE INTO purged_articles (source_id, dedup_key, purged_at)
             SELECT source_id, dedup_key, ?2 FROM articles
             WHERE is_read = 1 AND is_kept = 0 AND received_at < ?1",
        )?
        .execute(params![before, now])?;
        let deleted = tx
            .prepare_cached(
                "DELETE FROM articles WHERE is_read = 1 AND is_kept = 0 AND received_at < ?1",
            )?
            .execute(params![before])?;
        tx.prepare_cached("DELETE FROM purged_articles WHERE purged_at < ?1")?
            .execute(params![forget_before])?;
        tx.commit()?;
        Ok(deleted as u64)
    }
}
