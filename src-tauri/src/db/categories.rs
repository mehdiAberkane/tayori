use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use super::{Database, DbError, DbResult};

/// Catégorie de sources (IA, sécurité, anime…).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    pub id: i64,
    pub name: String,
    /// Couleur `#rrggbb`, validée par l'appelant.
    pub color: Option<String>,
    /// Les nouveaux articles de ses sources sont notifiés.
    pub notify: bool,
}

fn unique_to_exists(e: rusqlite::Error) -> DbError {
    match &e {
        rusqlite::Error::SqliteFailure(err, _)
            if err.extended_code.get() == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE =>
        {
            DbError::CategoryAlreadyExists
        }
        _ => e.into(),
    }
}

impl Database {
    /// Crée une catégorie ; le nom est unique sans tenir compte de la casse.
    pub fn insert_category(&self, name: &str, color: Option<&str>) -> DbResult<i64> {
        self.conn
            .prepare_cached("INSERT INTO categories (name, color) VALUES (?1, ?2)")?
            .execute(params![name, color])
            .map_err(unique_to_exists)?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn get_category(&self, id: i64) -> DbResult<Option<Category>> {
        Ok(self
            .conn
            .prepare_cached("SELECT id, name, color, notify FROM categories WHERE id = ?1")?
            .query_row(params![id], |row| {
                Ok(Category {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    color: row.get(2)?,
                    notify: row.get(3)?,
                })
            })
            .optional()?)
    }

    /// Toutes les catégories, par nom.
    pub fn list_categories(&self) -> DbResult<Vec<Category>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT id, name, color, notify FROM categories ORDER BY name, id")?;
        let rows = stmt.query_map([], |row| {
            Ok(Category {
                id: row.get(0)?,
                name: row.get(1)?,
                color: row.get(2)?,
                notify: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Renomme une catégorie ; `false` si elle n'existe pas.
    pub fn rename_category(&self, id: i64, name: &str) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("UPDATE categories SET name = ?2 WHERE id = ?1")?
            .execute(params![id, name])
            .map_err(unique_to_exists)?;
        Ok(n > 0)
    }

    pub fn set_category_color(&self, id: i64, color: Option<&str>) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("UPDATE categories SET color = ?2 WHERE id = ?1")?
            .execute(params![id, color])?;
        Ok(n > 0)
    }

    /// Supprime une catégorie. Ses sources ne sont pas supprimées : elles
    /// passent « Sans catégorie » (clé étrangère `ON DELETE SET NULL`).
    pub fn delete_category(&self, id: i64) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("DELETE FROM categories WHERE id = ?1")?
            .execute(params![id])?;
        Ok(n > 0)
    }

    /// Range une source dans une catégorie, ou la sort de toute catégorie
    /// (`None`). `false` si la source n'existe pas ; une catégorie inconnue est
    /// refusée par la clé étrangère.
    pub fn set_source_category(&self, source_id: i64, category_id: Option<i64>) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("UPDATE sources SET category_id = ?2 WHERE id = ?1")?
            .execute(params![source_id, category_id])?;
        Ok(n > 0)
    }
}
