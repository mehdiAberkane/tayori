//! Mots-clés, réglages de notification et nouveaux articles à annoncer.

use rusqlite::{OptionalExtension, params};

use super::{Database, DbError, DbResult};
use crate::alerts::keywords::{Keyword, KeywordMode};
use crate::alerts::notify::NewItem;

/// Articles à annoncer : voir `new_items_after`.
pub(super) const NEW_ITEMS_SQL: &str = "
    SELECT a.title, a.summary, s.title, s.notify OR coalesce(c.notify, 0), a.id, a.source_id,
           a.notify_pending
    FROM articles a
    JOIN sources s ON s.id = a.source_id
    LEFT JOIN categories c ON c.id = s.category_id
    WHERE a.id IN (SELECT id FROM articles WHERE id > ?1
                   UNION SELECT id FROM articles WHERE notify_pending = 1)
      AND a.is_read = 0
    ORDER BY a.sort_at DESC, a.id DESC
    LIMIT ?2";

impl Database {
    /// Tous les mots-clés, par mot.
    pub fn list_keywords(&self) -> DbResult<Vec<Keyword>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, word, mode, whole_word, notify FROM keywords
             ORDER BY word COLLATE NOCASE, id",
        )?;
        let rows = stmt.query_map([], |row| {
            let mode: String = row.get(2)?;
            Ok(Keyword {
                id: row.get(0)?,
                word: row.get(1)?,
                // La contrainte CHECK de la table n'accepte que ces deux valeurs.
                mode: KeywordMode::from_db(&mode).unwrap_or(KeywordMode::Watch),
                whole_word: row.get(3)?,
                notify: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn count_keywords(&self) -> DbResult<usize> {
        let n: i64 = self
            .conn
            .prepare_cached("SELECT count(*) FROM keywords")?
            .query_row([], |row| row.get(0))?;
        Ok(usize::try_from(n).unwrap_or(usize::MAX))
    }

    /// Ajoute un mot-clé (déjà validé) ; un mot-clé masqué ne notifie jamais.
    pub fn insert_keyword(
        &self,
        word: &str,
        mode: KeywordMode,
        whole_word: bool,
        notify: bool,
    ) -> DbResult<i64> {
        let notify = notify && mode == KeywordMode::Watch;
        self.conn
            .prepare_cached(
                "INSERT INTO keywords (word, mode, whole_word, notify) VALUES (?1, ?2, ?3, ?4)",
            )?
            .execute(params![word, mode.as_db(), whole_word, notify])
            .map_err(|e| match &e {
                rusqlite::Error::SqliteFailure(err, _)
                    if err.extended_code.get() == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE =>
                {
                    DbError::KeywordAlreadyExists
                }
                _ => e.into(),
            })?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn delete_keyword(&self, id: i64) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("DELETE FROM keywords WHERE id = ?1")?
            .execute(params![id])?;
        Ok(n > 0)
    }

    pub fn set_source_notify(&self, id: i64, notify: bool) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("UPDATE sources SET notify = ?2 WHERE id = ?1")?
            .execute(params![id, notify])?;
        Ok(n > 0)
    }

    pub fn set_category_notify(&self, id: i64, notify: bool) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("UPDATE categories SET notify = ?2 WHERE id = ?1")?
            .execute(params![id, notify])?;
        Ok(n > 0)
    }

    /// Identifiant du dernier article enregistré (0 s'il n'y en a aucun).
    pub fn last_article_id(&self) -> DbResult<i64> {
        Ok(self
            .conn
            .prepare_cached("SELECT max(id) FROM articles")?
            .query_row([], |row| row.get::<_, Option<i64>>(0))
            .optional()?
            .flatten()
            .unwrap_or(0))
    }

    /// Articles non lus enregistrés après `after_id`, ou qu'une règle demande
    /// d'annoncer (un avis connu dont la sévérité vient d'arriver), avec leur source et si
    /// elle (ou sa catégorie) envoie des notifications. Au plus `limit`.
    /// Deux lectures d'index réunies, jamais tous les non-lus (TAY-55).
    pub fn new_items_after(&self, after_id: i64, limit: u32) -> DbResult<Vec<NewItem>> {
        let mut stmt = self.conn.prepare_cached(NEW_ITEMS_SQL)?;
        let rows = stmt.query_map(params![after_id, limit], |row| {
            let item = NewItem {
                title: row.get(0)?,
                summary: row.get(1)?,
                source_title: row.get(2)?,
                source_notifies: row.get(3)?,
                rule_notifies: row.get(6)?,
                products: Vec::new(),
            };
            Ok((item, row.get(4)?, row.get(5)?))
        })?;
        let mut found: Vec<(NewItem, i64, i64)> = rows.collect::<Result<_, _>>()?;
        if self.products_notify()?
            && let Some(mut finder) = self.product_finder()?
        {
            for (item, id, source_id) in &mut found {
                item.products = finder.find(*id, *source_id, &item.title)?;
            }
        }
        Ok(found.into_iter().map(|(item, ..)| item).collect())
    }
}
