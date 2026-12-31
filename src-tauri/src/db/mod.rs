//! Base SQLite locale : sources suivies et leurs articles.
//!
//! Toutes les requêtes sont préparées avec des paramètres liés ; aucune n'est
//! construite par concaténation. Les écritures groupées passent par une
//! transaction, pour que la base reste cohérente même si l'application est
//! coupée en pleine écriture.

mod alerts;
mod appearance;
mod article_filter;
mod articles;
mod cards;
mod categories;
mod cves;
mod digests;
mod full_text;
mod groups;
mod health;
mod highlights;
mod migrations;
mod products;
mod releases;
mod retention;
mod rules;
mod saved_searches;
mod settings;
mod sources;
mod summaries;
mod sync;
mod sync_marks;
mod sync_migrations;
mod transfer;
mod triage;
mod unread;
mod vulns;

use std::fmt;
use std::path::Path;

use rusqlite::{Connection, OpenFlags};

pub use appearance::{Appearance, FULL_STRENGTH, ThemeMode};
pub use article_filter::{ArticleFilter, ArticleQuery, ArticleScope, fts_query};
pub(crate) use articles::dedup_key;
pub use articles::{
    Article, InsertReport, MAX_INDEXED_CHARS, NewArticle, UnreadCount, UnreadCounts, index_text,
    index_texts,
};
pub use categories::Category;
pub use cves::{AffectedProduct, CveSheet, MAX_SHEET_ARTICLES};
pub use digests::{Digest, DigestArticle, DigestTopic, KEEP_DAYS};
pub use full_text::{FullText, is_video};
pub use health::{MOVE_CONFIRM_SECS, Publications};
pub use highlights::{
    Highlight, HighlightEntry, MAX_HIGHLIGHT_CHARS, MAX_HIGHLIGHTS, MAX_HIGHLIGHTS_PER_ARTICLE,
};
pub use migrations::SCHEMA_VERSION;
pub use releases::{AgendaStatus, DueRelease, Release, Reminder};
pub use retention::{MAX_ARTICLES_PER_SOURCE, MAX_PURGED_PER_SOURCE, PurgeLimits};
pub use saved_searches::{MAX_SAVED_SEARCHES, SavedSearch};
pub use settings::{AiProvider, AiSettings, ScheduleState, Settings};
pub use sources::{FetchState, NewSource, Source};
pub use summaries::{MAX_ARTICLE_SUMMARIES, StoredSummary};
pub use sync::{SyncItem, SyncKey, SyncPeer};
pub use sync_marks::{MarkId, MarkKind, MarkValue, MarkedArticle, mark_key};
pub use transfer::SavedArticle;
pub use triage::Triage;
pub use vulns::ExploitedState;

/// Nom du fichier de la base dans le dossier de données de l'application.
pub const DB_FILE_NAME: &str = "tayori.db";

#[derive(Debug)]
pub enum DbError {
    Sqlite(rusqlite::Error),
    Io(std::io::Error),
    /// La base a été écrite par une version plus récente de l'application.
    SchemaTooNew {
        found: u32,
        supported: u32,
    },
    /// Une source avec la même adresse de flux est déjà suivie.
    SourceAlreadyExists,
    /// Une catégorie porte déjà ce nom.
    CategoryAlreadyExists,
    /// Ce mot-clé existe déjà (avec le même rôle).
    KeywordAlreadyExists,
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DbError::Sqlite(e) => write!(f, "erreur SQLite : {e}"),
            DbError::Io(e) => write!(f, "erreur d'accès au fichier de la base : {e}"),
            DbError::SchemaTooNew { found, supported } => write!(
                f,
                "la base est en version {found}, cette version de Tayori ne connaît que la version {supported} : mettez l'application à jour"
            ),
            DbError::SourceAlreadyExists => write!(f, "cette source est déjà suivie"),
            DbError::CategoryAlreadyExists => write!(f, "une catégorie porte déjà ce nom"),
            DbError::KeywordAlreadyExists => write!(f, "ce mot-clé existe déjà"),
        }
    }
}

impl From<DbError> for String {
    fn from(e: DbError) -> Self {
        e.to_string()
    }
}

impl std::error::Error for DbError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            DbError::Sqlite(e) => Some(e),
            DbError::Io(e) => Some(e),
            DbError::SchemaTooNew { .. }
            | DbError::SourceAlreadyExists
            | DbError::CategoryAlreadyExists
            | DbError::KeywordAlreadyExists => None,
        }
    }
}

impl From<rusqlite::Error> for DbError {
    fn from(e: rusqlite::Error) -> Self {
        DbError::Sqlite(e)
    }
}

impl From<std::io::Error> for DbError {
    fn from(e: std::io::Error) -> Self {
        DbError::Io(e)
    }
}

pub type DbResult<T> = Result<T, DbError>;

pub struct Database {
    conn: Connection,
}

impl Database {
    /// Ouvre (ou crée) la base au chemin donné, puis applique les migrations.
    pub fn open(path: &Path) -> DbResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        // À faire avant WAL, qui écrit l'en-tête d'une base neuve. Si la réécriture
        // d'une ancienne base échoue (disque plein), elle reste utilisable telle
        // quelle et sera retentée à la prochaine ouverture.
        let _ = Self::enable_incremental_vacuum(&conn);
        // WAL : une écriture interrompue ne corrompt pas la base, et la lecture
        // n'est pas bloquée pendant une actualisation.
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(conn)
    }

    /// Seconde connexion, en lecture seule, sur une base déjà ouverte par
    /// `open` : grâce à WAL, les listes et les compteurs n'attendent pas une
    /// actualisation qui écrit (TAY-52). Aucune migration : `open` les a faites.
    pub fn open_reader(path: &Path) -> DbResult<Self> {
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_URI;
        let conn = Connection::open_with_flags(path, flags)?;
        // Toute écriture est refusée par SQLite lui-même.
        conn.pragma_update(None, "query_only", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Self::tune(&conn)?;
        products::register(&conn)?;
        Ok(Self { conn })
    }

    /// Cache de 16 Mo (2 Mo par défaut) et tables temporaires (tris, `IN`) en
    /// mémoire, plutôt que sur le disque (TAY-61).
    fn tune(conn: &Connection) -> DbResult<()> {
        conn.pragma_update(None, "cache_size", -16_000)?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        Ok(())
    }

    /// Base en mémoire, pour les tests.
    pub fn open_in_memory() -> DbResult<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> DbResult<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Self::tune(&conn)?;
        products::register(&conn)?;
        migrations::migrate(&mut conn, migrations::MIGRATIONS)?;
        let mut db = Self { conn };
        db.index_old_cves()?;
        db.group_old_articles()?;
        Ok(db)
    }

    /// Exécute `work` d'un bloc : une erreur annule tout ce qu'il a écrit.
    pub fn atomically<T, E: From<DbError>>(
        &mut self,
        work: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<T, E> {
        let run = |db: &Self, sql| db.conn.execute_batch(sql).map_err(DbError::from);
        run(self, "BEGIN IMMEDIATE")?;
        let result = work(self).and_then(|value| {
            run(self, "COMMIT")?;
            Ok(value)
        });
        if result.is_err() && !self.conn.is_autocommit() {
            run(self, "ROLLBACK")?;
        }
        result
    }

    /// Numéro de version du schéma de la base ouverte.
    pub fn schema_version(&self) -> DbResult<u32> {
        migrations::current_version(&self.conn)
    }
}

#[cfg(test)]
mod tests;
