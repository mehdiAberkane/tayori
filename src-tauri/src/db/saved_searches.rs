//! Recherches enregistrées : une recherche et ses filtres, rangées dans la
//! barre latérale avec leur nombre de non-lus (TAY-66).

use rusqlite::{Row, params};

use super::article_filter::{ArticleFilter, ArticleScope, FilterSql};
use super::{Database, DbResult};

/// Recherches enregistrées au plus.
pub const MAX_SAVED_SEARCHES: i64 = 50;

/// Une recherche enregistrée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedSearch {
    pub id: i64,
    pub name: String,
    pub search: String,
    pub scope: ArticleScope,
    pub exploited_only: bool,
    pub products_only: bool,
}

fn scope_columns(scope: ArticleScope) -> (&'static str, Option<i64>) {
    match scope {
        ArticleScope::All => ("all", None),
        ArticleScope::Kept => ("kept", None),
        ArticleScope::Source(id) => ("source", Some(id)),
        ArticleScope::Category(id) => ("category", id),
    }
}

fn from_row(row: &Row<'_>) -> rusqlite::Result<SavedSearch> {
    let kind: String = row.get(3)?;
    let id: Option<i64> = row.get(4)?;
    let scope = match (kind.as_str(), id) {
        ("source", Some(id)) => ArticleScope::Source(id),
        ("category", id) => ArticleScope::Category(id),
        ("kept", _) => ArticleScope::Kept,
        _ => ArticleScope::All,
    };
    Ok(SavedSearch {
        id: row.get(0)?,
        name: row.get(1)?,
        search: row.get(2)?,
        scope,
        exploited_only: row.get(5)?,
        products_only: row.get(6)?,
    })
}

impl Database {
    /// Les recherches enregistrées, dans l'ordre où elles l'ont été.
    pub fn saved_searches(&self) -> DbResult<Vec<SavedSearch>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, name, search, scope_kind, scope_id, exploited_only, products_only
             FROM saved_searches ORDER BY id",
        )?;
        let rows = stmt.query_map([], from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Enregistre une recherche ; `None` si `MAX_SAVED_SEARCHES` sont déjà là.
    pub fn save_search(&self, search: &SavedSearch, now: i64) -> DbResult<Option<i64>> {
        let (kind, scope_id) = scope_columns(search.scope);
        let n = self
            .conn
            .prepare_cached(
                "INSERT INTO saved_searches
                    (name, search, scope_kind, scope_id, exploited_only, products_only, created_at)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7
                 WHERE (SELECT count(*) FROM saved_searches) < ?8",
            )?
            .execute(params![
                search.name,
                search.search,
                kind,
                scope_id,
                search.exploited_only,
                search.products_only,
                now,
                MAX_SAVED_SEARCHES
            ])?;
        Ok((n > 0).then(|| self.conn.last_insert_rowid()))
    }

    /// Oublie une recherche enregistrée ; `false` si elle n'existe pas.
    pub fn delete_saved_search(&self, id: i64) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("DELETE FROM saved_searches WHERE id = ?1")?
            .execute([id])?;
        Ok(n > 0)
    }

    /// Non-lus qui correspondent au filtre (0 si la recherche ne peut rien trouver).
    pub fn count_unread(&self, filter: &ArticleFilter) -> DbResult<u64> {
        let Some(mut sql) = FilterSql::new(filter) else {
            return Ok(0);
        };
        sql.conditions.push("is_read = 0");
        let text = format!(
            "SELECT count(*) FROM articles WHERE {}",
            sql.conditions.join(" AND ")
        );
        let n: i64 = self
            .conn
            .prepare_cached(&text)?
            .query_row(sql.params().as_slice(), |row| row.get(0))?;
        Ok(n.unsigned_abs())
    }
}
