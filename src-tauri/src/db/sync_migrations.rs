//! Migrations de la synchronisation entre ordinateurs, à leur place dans la liste
//! de `migrations`. Comme les autres, on n'y touche plus une fois publiées.

/// Version 32 : synchronisation entre ordinateurs par un dossier partagé
/// (TAY-79) : l'état commun, et les fichiers des autres déjà lus. Vides tant
/// qu'elle n'est pas activée ; hors de la sauvegarde.
pub(super) const V32: &str = r#"
    CREATE TABLE sync_items (
        kind     TEXT    NOT NULL,
        key      TEXT    NOT NULL,
        value    TEXT    NOT NULL,
        deleted  INTEGER NOT NULL CHECK (deleted IN (0, 1)),
        clock    INTEGER NOT NULL,
        device   TEXT    NOT NULL,
        local    TEXT,
        local_id TEXT,
        PRIMARY KEY (kind, key)
    ) WITHOUT ROWID;
    CREATE TABLE sync_peers (
        file       TEXT PRIMARY KEY,
        name       TEXT NOT NULL,
        written_at INTEGER,
        stamp      TEXT,
        error      TEXT
    ) WITHOUT ROWID;
    "#;

/// Version 33 : lu et gardé partagés entre ordinateurs (TAY-80). Les
/// déclencheurs notent ce qui change ici, seulement une fois la première
/// fusion faite (`sync_joined`).
pub(super) const V33: &str = r#"
    CREATE TABLE sync_marks (
        source_id INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
        key       TEXT    NOT NULL,
        kept      INTEGER NOT NULL CHECK (kept IN (0, 1)),
        value     INTEGER NOT NULL CHECK (value IN (0, 1)),
        clock     INTEGER NOT NULL,
        device    TEXT    NOT NULL,
        PRIMARY KEY (source_id, key, kept)
    ) WITHOUT ROWID;
    CREATE TABLE sync_touched (
        source_id INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
        dedup_key TEXT    NOT NULL,
        kept      INTEGER NOT NULL,
        value     INTEGER NOT NULL,
        at        INTEGER NOT NULL,
        PRIMARY KEY (source_id, dedup_key, kept)
    ) WITHOUT ROWID;
    CREATE TRIGGER sync_touch_read AFTER UPDATE OF is_read ON articles
    WHEN old.is_read <> new.is_read
        AND (SELECT value FROM settings WHERE key = 'sync_joined') = '1'
    BEGIN
        INSERT OR REPLACE INTO sync_touched (source_id, dedup_key, kept, value, at)
        VALUES (new.source_id, new.dedup_key, 0, new.is_read,
                CAST(unixepoch('subsec') * 1000 AS INTEGER));
    END;
    CREATE TRIGGER sync_touch_kept AFTER UPDATE OF is_kept ON articles
    WHEN old.is_kept <> new.is_kept
        AND (SELECT value FROM settings WHERE key = 'sync_joined') = '1'
    BEGIN
        INSERT OR REPLACE INTO sync_touched (source_id, dedup_key, kept, value, at)
        VALUES (new.source_id, new.dedup_key, 1, new.is_kept,
                CAST(unixepoch('subsec') * 1000 AS INTEGER));
    END;
    "#;

/// Version 34 : le suivi des avis se partage comme lu et gardé (TAY-81) :
/// `state` vaut 0 (lu), 1 (gardé) ou 2 (suivi), et `value` 0 ou 1, ou pour le
/// suivi 1 (corrigé) ou 2 (non concerné).
pub(super) const V34: &str = r#"
    DROP TRIGGER sync_touch_read;
    DROP TRIGGER sync_touch_kept;
    ALTER TABLE sync_marks RENAME TO old_marks;
    ALTER TABLE sync_touched RENAME TO old_touched;
    CREATE TABLE sync_marks (
        source_id INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
        key       TEXT    NOT NULL,
        state     INTEGER NOT NULL CHECK (state IN (0, 1, 2)),
        value     INTEGER NOT NULL CHECK (value IN (0, 1, 2)),
        clock     INTEGER NOT NULL,
        device    TEXT    NOT NULL,
        PRIMARY KEY (source_id, key, state)
    ) WITHOUT ROWID;
    CREATE TABLE sync_touched (
        source_id INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
        dedup_key TEXT    NOT NULL,
        state     INTEGER NOT NULL CHECK (state IN (0, 1, 2)),
        value     INTEGER NOT NULL CHECK (value IN (0, 1, 2)),
        at        INTEGER NOT NULL,
        PRIMARY KEY (source_id, dedup_key, state)
    ) WITHOUT ROWID;
    INSERT INTO sync_marks SELECT source_id, key, kept, value, clock, device FROM old_marks;
    INSERT INTO sync_touched SELECT source_id, dedup_key, kept, value, at FROM old_touched;
    DROP TABLE old_marks;
    DROP TABLE old_touched;
    CREATE TRIGGER sync_touch_read AFTER UPDATE OF is_read ON articles
    WHEN old.is_read <> new.is_read
        AND (SELECT value FROM settings WHERE key = 'sync_joined') = '1'
    BEGIN
        INSERT OR REPLACE INTO sync_touched (source_id, dedup_key, state, value, at)
        VALUES (new.source_id, new.dedup_key, 0, new.is_read,
                CAST(unixepoch('subsec') * 1000 AS INTEGER));
    END;
    CREATE TRIGGER sync_touch_kept AFTER UPDATE OF is_kept ON articles
    WHEN old.is_kept <> new.is_kept
        AND (SELECT value FROM settings WHERE key = 'sync_joined') = '1'
    BEGIN
        INSERT OR REPLACE INTO sync_touched (source_id, dedup_key, state, value, at)
        VALUES (new.source_id, new.dedup_key, 1, new.is_kept,
                CAST(unixepoch('subsec') * 1000 AS INTEGER));
    END;
    CREATE TRIGGER sync_touch_triage AFTER UPDATE OF triage ON articles
    WHEN old.triage IS NOT new.triage
        AND (SELECT value FROM settings WHERE key = 'sync_joined') = '1'
    BEGIN
        INSERT OR REPLACE INTO sync_touched (source_id, dedup_key, state, value, at)
        VALUES (new.source_id, new.dedup_key, 2,
                CASE new.triage WHEN 'fixed' THEN 1 WHEN 'not_affected' THEN 2 ELSE 0 END,
                CAST(unixepoch('subsec') * 1000 AS INTEGER));
    END;
    "#;
