//! Agenda des sorties : la semaine affichée, et les rappels demandés.

use rusqlite::{OptionalExtension, params};
use serde::{Serialize, Serializer};

use super::{Database, DbResult};
use crate::agenda::{FORGET_REMINDER_AFTER_SECS, MAX_REMINDERS};

const KEY_ENABLED: &str = "agenda_enabled";
const KEY_FETCHED_AT: &str = "agenda_fetched_at";

/// Un épisode qui sort. Les titres viennent d'un site : texte brut, déjà borné.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub id: i64,
    pub series_id: i64,
    pub title: String,
    /// Titre anglais, s'il est différent.
    pub alt_title: Option<String>,
    pub episode: Option<u32>,
    /// Nombre d'épisodes prévus.
    pub episodes: Option<u32>,
    pub airs_at: i64,
    /// Adresse de l'affiche, déjà vérifiée (`anilist::cover_url`). La fenêtre
    /// ne sait que si elle existe : elle demande l'image par le numéro de série.
    #[serde(rename = "hasCover", serialize_with = "exists")]
    pub cover: Option<String>,
}

fn exists<S: Serializer>(value: &Option<String>, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_bool(value.is_some())
}

/// Série dont les sorties sont annoncées.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reminder {
    pub series_id: i64,
    pub title: String,
}

/// Sortie à annoncer aujourd'hui.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueRelease {
    pub title: String,
    pub episode: Option<u32>,
    /// Heure locale, `HH:MM`.
    pub time: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgendaStatus {
    pub enabled: bool,
    pub fetched_at: Option<i64>,
}

impl Database {
    pub fn agenda_status(&self) -> DbResult<AgendaStatus> {
        Ok(AgendaStatus {
            enabled: self.setting(KEY_ENABLED)?.as_deref() == Some("1"),
            fetched_at: self.setting(KEY_FETCHED_AT)?.and_then(|v| v.parse().ok()),
        })
    }

    /// Active ou coupe l'agenda. Coupé, il ne reste rien des sorties ; les rappels
    /// sont gardés pour son retour.
    pub fn set_agenda_enabled(&mut self, enabled: bool) -> DbResult<()> {
        self.atomically(|db| {
            db.set_setting(KEY_ENABLED, if enabled { "1" } else { "0" })?;
            if !enabled {
                db.conn.execute_batch("DELETE FROM releases")?;
                db.set_setting(KEY_FETCHED_AT, "")?;
            }
            Ok(())
        })
    }

    /// Du début d'aujourd'hui (heure locale) au début du jour `days` plus loin.
    pub fn local_days(&self, now: i64, days: u32) -> DbResult<(i64, i64)> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT unixepoch(date(?1, 'unixepoch', 'localtime'), 'utc'),
                        unixepoch(date(?1, 'unixepoch', 'localtime', '+' || ?2 || ' days'), 'utc')",
            )?
            .query_row(params![now, days], |row| Ok((row.get(0)?, row.get(1)?)))?)
    }

    /// Remplace la semaine par celle qui vient d'être reçue. Une sortie déjà annoncée
    /// ne l'est pas deux fois, sauf si elle change de jour.
    pub fn save_releases(&mut self, releases: &[Release], now: i64) -> DbResult<()> {
        self.atomically(|db| {
            db.conn.execute_batch(
                "CREATE TEMP TABLE IF NOT EXISTS announced (id INTEGER PRIMARY KEY, day TEXT);
                 DELETE FROM announced;
                 INSERT INTO announced
                     SELECT id, date(airs_at, 'unixepoch', 'localtime') FROM releases WHERE notified = 1;
                 DELETE FROM releases;",
            )?;
            let mut insert = db.conn.prepare_cached(
                "INSERT OR IGNORE INTO releases
                    (id, series_id, title, alt_title, episode, episodes, airs_at, cover, notified)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, EXISTS (
                    SELECT 1 FROM announced
                    WHERE id = ?1 AND day = date(?7, 'unixepoch', 'localtime')))",
            )?;
            for r in releases {
                insert.execute(params![
                    r.id,
                    r.series_id,
                    r.title,
                    r.alt_title,
                    r.episode,
                    r.episodes,
                    r.airs_at,
                    r.cover
                ])?;
            }
            drop(insert);
            db.conn
                .prepare_cached(
                    "UPDATE release_reminders SET seen_at = ?1
                     WHERE series_id IN (SELECT series_id FROM releases)",
                )?
                .execute(params![now])?;
            db.conn
                .prepare_cached("DELETE FROM release_reminders WHERE seen_at < ?1")?
                .execute(params![now - FORGET_REMINDER_AFTER_SECS])?;
            db.set_setting(KEY_FETCHED_AT, &now.to_string())
        })
    }

    /// Sorties classées à partir de `from`, dans l'ordre.
    pub fn list_releases(&self, from: i64) -> DbResult<Vec<Release>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, series_id, title, alt_title, episode, episodes, airs_at, cover
             FROM releases WHERE airs_at >= ?1 ORDER BY airs_at, title, id",
        )?;
        let rows = stmt.query_map(params![from], |row| {
            Ok(Release {
                id: row.get(0)?,
                series_id: row.get(1)?,
                title: row.get(2)?,
                alt_title: row.get(3)?,
                episode: row.get(4)?,
                episodes: row.get(5)?,
                airs_at: row.get(6)?,
                cover: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn list_reminders(&self) -> DbResult<Vec<Reminder>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT series_id, title FROM release_reminders
             ORDER BY title COLLATE NOCASE, series_id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Reminder {
                series_id: row.get(0)?,
                title: row.get(1)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Titre d'une série de l'agenda ou des rappels ; `None` si elle est inconnue.
    pub fn series_title(&self, series_id: i64) -> DbResult<Option<String>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT title FROM releases WHERE series_id = ?1
                 UNION ALL SELECT title FROM release_reminders WHERE series_id = ?1 LIMIT 1",
            )?
            .query_row(params![series_id], |row| row.get(0))
            .optional()?)
    }

    /// Adresse de l'affiche d'une série de la semaine affichée.
    pub fn series_cover(&self, series_id: i64) -> DbResult<Option<String>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT cover FROM releases WHERE series_id = ?1 AND cover IS NOT NULL LIMIT 1",
            )?
            .query_row(params![series_id], |row| row.get(0))
            .optional()?)
    }

    /// Ajoute un rappel ; faux si leur nombre est déjà au maximum.
    pub fn add_reminder(&self, reminder: &Reminder, now: i64) -> DbResult<bool> {
        let written = self
            .conn
            .prepare_cached(
                "INSERT INTO release_reminders (series_id, title, seen_at)
                 SELECT ?1, ?2, ?3
                 WHERE (SELECT count(*) FROM release_reminders WHERE series_id <> ?1) < ?4
                 ON CONFLICT (series_id) DO UPDATE SET title = excluded.title",
            )?
            .execute(params![
                reminder.series_id,
                reminder.title,
                now,
                MAX_REMINDERS as i64
            ])?;
        Ok(written > 0)
    }

    pub fn delete_reminder(&self, series_id: i64) -> DbResult<()> {
        self.conn
            .prepare_cached("DELETE FROM release_reminders WHERE series_id = ?1")?
            .execute(params![series_id])?;
        Ok(())
    }

    /// Note comme annoncées les sorties du jour que `filter` désigne, et les rend.
    fn announce(
        &self,
        now: i64,
        from_hour: u32,
        series_id: Option<i64>,
    ) -> DbResult<Vec<DueRelease>> {
        let mut stmt = self.conn.prepare_cached(
            "UPDATE releases SET notified = 1
             WHERE notified = 0
               AND date(airs_at, 'unixepoch', 'localtime') = date(?1, 'unixepoch', 'localtime')
               AND CAST(strftime('%H', ?1, 'unixepoch', 'localtime') AS INTEGER) >= ?2
               AND series_id IN (SELECT series_id FROM release_reminders)
               AND (?3 IS NULL OR series_id = ?3)
             RETURNING airs_at, title, episode, strftime('%H:%M', airs_at, 'unixepoch', 'localtime')",
        )?;
        let rows = stmt.query_map(params![now, from_hour, series_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                DueRelease {
                    title: row.get(1)?,
                    episode: row.get(2)?,
                    time: row.get(3)?,
                },
            ))
        })?;
        let mut due = rows.collect::<Result<Vec<_>, _>>()?;
        due.sort_by(|(a, x), (b, y)| a.cmp(b).then_with(|| x.title.cmp(&y.title)));
        Ok(due.into_iter().map(|(_, r)| r).collect())
    }

    /// Sorties du jour à annoncer, une seule fois, à partir de `from_hour` (heure locale).
    pub fn take_due_releases(&self, now: i64, from_hour: u32) -> DbResult<Vec<DueRelease>> {
        self.announce(now, from_hour, None)
    }

    /// Un rappel demandé après l'heure de l'annonce : l'utilisateur vient de voir la
    /// sortie du jour, inutile de la lui annoncer.
    pub fn skip_today(&self, series_id: i64, now: i64, from_hour: u32) -> DbResult<()> {
        self.announce(now, from_hour, Some(series_id)).map(|_| ())
    }
}
