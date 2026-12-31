//! Ce que la synchronisation retient : l'état commun à tous les ordinateurs
//! (`sync_items`), les fichiers des autres déjà lus (`sync_peers`) et ses propres
//! réglages. Tout est propre à cet ordinateur, hors de la sauvegarde.

use rusqlite::{OptionalExtension, params};

use super::{Database, DbResult};

/// Un élément partagé : une source, une catégorie…
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncItem {
    pub kind: String,
    pub key: String,
    /// JSON ; pour un élément supprimé, son nouveau nom s'il a été renommé.
    pub value: String,
    pub deleted: bool,
    /// Moment du dernier changement, en millisecondes, et l'ordinateur qui l'a fait.
    pub clock: i64,
    pub device: String,
    /// Ce que cet ordinateur en a fait : la valeur lue dans la base juste après.
    /// Une différence avec la base est un changement fait ici depuis.
    pub local: Option<String>,
    /// Ligne de la base, pour reconnaître un renommage.
    pub local_id: Option<String>,
}

/// Fichier d'un autre ordinateur, tel que lu la dernière fois.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncPeer {
    pub file: String,
    pub name: String,
    pub written_at: Option<i64>,
    /// Taille et date du fichier lu ; `None` : à relire.
    pub stamp: Option<String>,
    pub error: Option<String>,
}

/// Réglages et état, rangés dans `settings`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncKey {
    /// Dossier partagé ; absent : synchronisation arrêtée.
    Folder,
    /// Identifiant de cet ordinateur dans le dossier.
    Device,
    /// Vide tant que la première fusion n'est pas faite.
    Joined,
    /// Empreintes acceptées de notre propre fichier.
    OwnHashes,
    OwnStamp,
    /// Empreinte des données de notre fichier, et sa date.
    OwnContent,
    OwnWrittenAt,
    /// Empreinte de notre fichier d'articles gardés.
    KeptContent,
    LastAt,
    LastError,
}

impl SyncKey {
    const ALL: [Self; 10] = [
        Self::Folder,
        Self::Device,
        Self::Joined,
        Self::OwnHashes,
        Self::OwnStamp,
        Self::OwnContent,
        Self::OwnWrittenAt,
        Self::KeptContent,
        Self::LastAt,
        Self::LastError,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Folder => "sync_folder",
            Self::Device => "sync_device",
            Self::Joined => "sync_joined",
            Self::OwnHashes => "sync_own_hashes",
            Self::OwnStamp => "sync_own_stamp",
            Self::OwnContent => "sync_own_content",
            Self::OwnWrittenAt => "sync_own_written_at",
            Self::KeptContent => "sync_kept_content",
            Self::LastAt => "sync_last_at",
            Self::LastError => "sync_last_error",
        }
    }
}

impl Database {
    /// Réglage de la synchronisation ; une valeur vide compte comme absente.
    pub fn sync_get(&self, key: SyncKey) -> DbResult<Option<String>> {
        Ok(self.setting(key.name())?.filter(|v| !v.is_empty()))
    }

    pub fn sync_set(&self, key: SyncKey, value: &str) -> DbResult<()> {
        self.set_setting(key.name(), value)
    }

    /// Oublie tout de la synchronisation, sauf l'identifiant de cet ordinateur :
    /// il reprendra son fichier s'il revient dans le même dossier.
    pub fn sync_reset(&self) -> DbResult<()> {
        for key in SyncKey::ALL {
            if key != SyncKey::Device {
                self.sync_set(key, "")?;
            }
        }
        self.conn.execute_batch(
            "DELETE FROM sync_items; DELETE FROM sync_peers;
             DELETE FROM sync_marks; DELETE FROM sync_touched;",
        )?;
        Ok(())
    }

    /// Nouvel identifiant tiré au hasard : 16 chiffres hexadécimaux.
    pub fn sync_random_id(&self) -> DbResult<String> {
        Ok(self
            .conn
            .query_row("SELECT lower(hex(randomblob(8)))", [], |r| r.get(0))?)
    }

    pub fn sync_items(&self) -> DbResult<Vec<SyncItem>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT kind, key, value, deleted, clock, device, local, local_id
             FROM sync_items ORDER BY kind, key",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(SyncItem {
                kind: r.get(0)?,
                key: r.get(1)?,
                value: r.get(2)?,
                deleted: r.get(3)?,
                clock: r.get(4)?,
                device: r.get(5)?,
                local: r.get(6)?,
                local_id: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Cet élément est-il connu, même supprimé ?
    pub fn has_sync_item(&self, kind: &str, key: &str) -> DbResult<bool> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM sync_items WHERE kind = ?1 AND key = ?2)",
            )?
            .query_row([kind, key], |r| r.get(0))?)
    }

    pub fn save_sync_item(&self, item: &SyncItem) -> DbResult<()> {
        self.conn
            .prepare_cached(
                "INSERT OR REPLACE INTO sync_items
                    (kind, key, value, deleted, clock, device, local, local_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?
            .execute(params![
                item.kind,
                item.key,
                item.value,
                item.deleted,
                item.clock,
                item.device,
                item.local,
                item.local_id
            ])?;
        Ok(())
    }

    /// Garde au plus `max` traces de suppression par type, les plus récentes.
    pub fn trim_sync_deletions(&self, max: usize) -> DbResult<()> {
        self.conn
            .prepare_cached(
                "DELETE FROM sync_items WHERE (kind, key) IN (
                    SELECT kind, key FROM (
                        SELECT kind, key, row_number() OVER
                            (PARTITION BY kind ORDER BY clock DESC, key) AS rank
                        FROM sync_items WHERE deleted = 1)
                    WHERE rank > ?1)",
            )?
            .execute([i64::try_from(max).unwrap_or(i64::MAX)])?;
        Ok(())
    }

    pub fn sync_peers(&self) -> DbResult<Vec<SyncPeer>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT file, name, written_at, stamp, error FROM sync_peers ORDER BY name, file",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(SyncPeer {
                file: r.get(0)?,
                name: r.get(1)?,
                written_at: r.get(2)?,
                stamp: r.get(3)?,
                error: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn save_sync_peer(&self, peer: &SyncPeer) -> DbResult<()> {
        self.conn
            .prepare_cached(
                "INSERT OR REPLACE INTO sync_peers (file, name, written_at, stamp, error)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?
            .execute(params![
                peer.file,
                peer.name,
                peer.written_at,
                peer.stamp,
                peer.error
            ])?;
        Ok(())
    }

    pub fn delete_sync_peer(&self, file: &str) -> DbResult<()> {
        self.conn
            .prepare_cached("DELETE FROM sync_peers WHERE file = ?1")?
            .execute([file])?;
        Ok(())
    }

    /// Catégorie de ce nom, sans tenir compte de la casse.
    pub fn category_id_by_name(&self, name: &str) -> DbResult<Option<i64>> {
        Ok(self
            .conn
            .prepare_cached("SELECT id FROM categories WHERE name = ?1 COLLATE NOCASE")?
            .query_row([name], |r| r.get(0))
            .optional()?)
    }

    /// Range dans `to` les sources de la catégorie `from`.
    pub fn move_category_sources(&self, from: i64, to: i64) -> DbResult<()> {
        self.conn
            .prepare_cached("UPDATE sources SET category_id = ?2 WHERE category_id = ?1")?
            .execute([from, to])?;
        Ok(())
    }

    /// Copie complète de la base dans `path`, qui ne doit pas exister.
    pub fn copy_to(&self, path: &std::path::Path) -> DbResult<()> {
        self.conn
            .execute("VACUUM INTO ?1", [path.to_string_lossy()])?;
        Ok(())
    }
}
