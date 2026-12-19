//! Suivi des avis qui touchent un produit surveillé (TAY-68).

use rusqlite::params;
use serde::{Deserialize, Serialize};

use super::{Database, DbResult};

/// Où en est un avis qui touche un produit surveillé (TAY-68).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Triage {
    Fixed,
    NotAffected,
}

impl Triage {
    pub fn as_str(self) -> &'static str {
        match self {
            Triage::Fixed => "fixed",
            Triage::NotAffected => "not_affected",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "fixed" => Some(Triage::Fixed),
            "not_affected" => Some(Triage::NotAffected),
            _ => None,
        }
    }
}

impl Database {
    /// Note où en est un avis ; `None` : de nouveau à traiter.
    pub fn set_triage(&self, article_id: i64, triage: Option<Triage>) -> DbResult<bool> {
        let n = self
            .conn
            .prepare_cached("UPDATE articles SET triage = ?2 WHERE id = ?1")?
            .execute(params![article_id, triage.map(Triage::as_str)])?;
        Ok(n > 0)
    }
}
