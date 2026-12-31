//! Migrations du schéma, numérotées par `PRAGMA user_version`.
//!
//! Chaque migration s'applique dans sa propre transaction, avec la mise à jour
//! du numéro de version : une migration interrompue n'est jamais à moitié faite.
//! On n'écrit jamais une migration déjà publiée : on en ajoute une nouvelle.

use rusqlite::Connection;

use super::{DbError, DbResult};

/// Migrations dans l'ordre : l'élément `i` fait passer la base de la version `i`
/// à la version `i + 1`.
pub(super) const MIGRATIONS: &[&str] = &[
    // Version 1 : catégories, sources et articles.
    r#"
    CREATE TABLE categories (
        id    INTEGER PRIMARY KEY,
        name  TEXT    NOT NULL UNIQUE COLLATE NOCASE,
        color TEXT
    );

    CREATE TABLE sources (
        id              INTEGER PRIMARY KEY,
        feed_url        TEXT    NOT NULL UNIQUE,
        site_url        TEXT,
        title           TEXT    NOT NULL,
        category_id     INTEGER REFERENCES categories(id) ON DELETE SET NULL,
        last_fetched_at INTEGER,
        last_error      TEXT,
        created_at      INTEGER NOT NULL
    );

    CREATE INDEX idx_sources_category ON sources(category_id);

    CREATE TABLE articles (
        id           INTEGER PRIMARY KEY,
        source_id    INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
        dedup_key    TEXT    NOT NULL,
        guid         TEXT,
        url          TEXT,
        title        TEXT    NOT NULL,
        summary      TEXT,
        author       TEXT,
        published_at INTEGER,
        received_at  INTEGER NOT NULL,
        sort_at      INTEGER NOT NULL,
        is_read      INTEGER NOT NULL DEFAULT 0 CHECK (is_read IN (0, 1)),
        is_kept      INTEGER NOT NULL DEFAULT 0 CHECK (is_kept IN (0, 1)),
        UNIQUE (source_id, dedup_key)
    );

    CREATE INDEX idx_articles_sort ON articles(sort_at DESC, id DESC);
    CREATE INDEX idx_articles_source_sort ON articles(source_id, sort_at DESC, id DESC);
    "#,
    // Version 2 : requêtes conditionnelles, « revenir plus tard », contenu des articles.
    r#"
    ALTER TABLE sources ADD COLUMN etag TEXT;
    ALTER TABLE sources ADD COLUMN last_modified TEXT;
    ALTER TABLE sources ADD COLUMN retry_after_until INTEGER;
    ALTER TABLE articles ADD COLUMN content TEXT;
    "#,
    // Version 3 : compter les non lus sans parcourir les articles lus.
    r#"
    CREATE INDEX idx_articles_unread ON articles(source_id) WHERE is_read = 0;
    "#,
    // Version 4 : actualisation automatique (intervalle par source, échecs
    // consécutifs), réglages, et trace des articles nettoyés.
    r#"
    ALTER TABLE sources ADD COLUMN refresh_interval_minutes INTEGER;
    ALTER TABLE sources ADD COLUMN consecutive_failures INTEGER NOT NULL DEFAULT 0;

    CREATE TABLE settings (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    ) WITHOUT ROWID;

    CREATE TABLE purged_articles (
        source_id INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
        dedup_key TEXT    NOT NULL,
        purged_at INTEGER NOT NULL,
        PRIMARY KEY (source_id, dedup_key)
    ) WITHOUT ROWID;
    "#,
    // Version 5 : recherche plein texte (insensible aux accents et à la casse)
    // et index des articles gardés. L'index est rempli par l'application avec
    // le texte brut ; les articles déjà là y entrent par leur titre et résumé.
    r#"
    CREATE VIRTUAL TABLE articles_fts USING fts5(
        title, summary, body,
        content = '',
        contentless_delete = 1,
        tokenize = 'unicode61 remove_diacritics 2'
    );
    INSERT INTO articles_fts (rowid, title, summary, body)
        SELECT id, title, coalesce(summary, ''), '' FROM articles;
    CREATE TRIGGER articles_fts_delete AFTER DELETE ON articles BEGIN
        DELETE FROM articles_fts WHERE rowid = old.id;
    END;
    CREATE INDEX idx_articles_kept ON articles(sort_at DESC, id DESC) WHERE is_kept = 1;
    "#,
    // Version 6 : types de sources (flux ou page web suivie) et sélecteur CSS
    // des liens d'articles d'une page suivie.
    r#"
    ALTER TABLE sources ADD COLUMN kind TEXT NOT NULL DEFAULT 'feed'
        CHECK (kind IN ('feed', 'page'));
    ALTER TABLE sources ADD COLUMN link_selector TEXT;
    "#,
    // Version 7 : mots-clés suivis ou masqués, et notifications par source et
    // par catégorie (coupées par défaut).
    r#"
    CREATE TABLE keywords (
        id         INTEGER PRIMARY KEY,
        word       TEXT    NOT NULL,
        mode       TEXT    NOT NULL CHECK (mode IN ('watch', 'mute')),
        whole_word INTEGER NOT NULL DEFAULT 0 CHECK (whole_word IN (0, 1)),
        notify     INTEGER NOT NULL DEFAULT 0 CHECK (notify IN (0, 1)),
        UNIQUE (word, mode)
    );
    ALTER TABLE sources ADD COLUMN notify INTEGER NOT NULL DEFAULT 0 CHECK (notify IN (0, 1));
    ALTER TABLE categories ADD COLUMN notify INTEGER NOT NULL DEFAULT 0 CHECK (notify IN (0, 1));
    "#,
    // Version 8 : les images ne se chargent plus d'office. L'ancien « oui » était
    // écrit avec n'importe quel autre réglage : ce n'était pas un choix.
    r#"
    DELETE FROM settings WHERE key = 'load_images' AND value = '1';
    "#,
    // Version 9 : trouver les vieux articles à nettoyer sans tout parcourir.
    r#"
    CREATE INDEX idx_articles_purge ON articles(is_read, received_at) WHERE is_kept = 0;
    "#,
    // Version 10 : veille de vulnérabilités. Sévérité et scores sur l'article ;
    // CVE citées et failles exploitées (catalogue KEV) à croiser.
    r#"
    ALTER TABLE articles ADD COLUMN severity TEXT
        CHECK (severity IN ('low', 'medium', 'high', 'critical'));
    ALTER TABLE articles ADD COLUMN cvss REAL;
    ALTER TABLE articles ADD COLUMN epss REAL;

    CREATE TABLE article_cves (
        article_id INTEGER NOT NULL REFERENCES articles(id) ON DELETE CASCADE,
        cve        TEXT    NOT NULL,
        PRIMARY KEY (article_id, cve)
    ) WITHOUT ROWID;
    CREATE INDEX idx_article_cves_cve ON article_cves(cve);

    CREATE TABLE exploited_cves (
        cve TEXT PRIMARY KEY
    ) WITHOUT ROWID;
    "#,
    // Version 11 : produits surveillés (noms et dépendances d'un SBOM) et produits
    // touchés par les avis. Les validateurs des avis sont oubliés : les avis déjà
    // reçus doivent être relus pour connaître leurs paquets.
    r#"
    ALTER TABLE sources ADD COLUMN is_vuln INTEGER NOT NULL DEFAULT 0;
    UPDATE sources SET is_vuln = 1, etag = NULL, last_modified = NULL
        WHERE feed_url IN (
            'https://www.cisa.gov/sites/default/files/feeds/known_exploited_vulnerabilities.json',
            'https://cert.cyber.gouv.fr/avis/feed/',
            'https://cert.cyber.gouv.fr/alerte/feed/')
        OR feed_url LIKE 'https://api.github.com/advisories?%'
        OR feed_url LIKE 'https://services.nvd.nist.gov/rest/json/cves/2.0?%';

    CREATE TABLE watched_projects (
        id          INTEGER PRIMARY KEY,
        name        TEXT    NOT NULL UNIQUE,
        imported_at INTEGER NOT NULL
    );
    CREATE TABLE watched_products (
        id         INTEGER PRIMARY KEY,
        project_id INTEGER REFERENCES watched_projects(id) ON DELETE CASCADE,
        ecosystem  TEXT    NOT NULL,
        name       TEXT    NOT NULL,
        version    TEXT    NOT NULL,
        label      TEXT    NOT NULL
    );
    CREATE UNIQUE INDEX idx_watched_products
        ON watched_products(coalesce(project_id, 0), ecosystem, name, version);
    CREATE INDEX idx_watched_products_name ON watched_products(ecosystem, name);

    CREATE TABLE affected_products (
        article_id INTEGER NOT NULL REFERENCES articles(id) ON DELETE CASCADE,
        ecosystem  TEXT    NOT NULL,
        name       TEXT    NOT NULL,
        range      TEXT    NOT NULL,
        PRIMARY KEY (article_id, ecosystem, name, range)
    ) WITHOUT ROWID;
    CREATE INDEX idx_affected_products_name ON affected_products(ecosystem, name);
    "#,
    // Version 12 : la liste des non lus, par date, sans parcourir les lus.
    r#"
    CREATE INDEX idx_articles_unread_sort ON articles(sort_at DESC, id DESC) WHERE is_read = 0;
    "#,
    // Version 13 : résumés du jour, un par catégorie (0 : sans catégorie). Le nom est
    // recopié : le résumé reste lisible si la catégorie est renommée ou supprimée.
    r#"
    CREATE TABLE digests (
        day         TEXT    NOT NULL,
        category_id INTEGER NOT NULL,
        category    TEXT,
        written_at  INTEGER NOT NULL,
        provider    TEXT    NOT NULL CHECK (provider IN ('ollama', 'claude')),
        text        TEXT    NOT NULL,
        articles    INTEGER NOT NULL,
        unread      INTEGER NOT NULL,
        PRIMARY KEY (day, category_id)
    ) WITHOUT ROWID;
    "#,
    // Version 14 : agenda des sorties de la semaine, et séries à rappeler.
    r#"
    CREATE TABLE releases (
        id        INTEGER PRIMARY KEY,
        series_id INTEGER NOT NULL,
        title     TEXT    NOT NULL,
        alt_title TEXT,
        episode   INTEGER,
        episodes  INTEGER,
        airs_at   INTEGER NOT NULL,
        notified  INTEGER NOT NULL DEFAULT 0 CHECK (notified IN (0, 1))
    );
    CREATE TABLE release_reminders (
        series_id INTEGER PRIMARY KEY,
        title     TEXT    NOT NULL,
        seen_at   INTEGER NOT NULL
    );
    "#,
    // Version 15 : doublons. `group_id` réunit les articles de plusieurs sources qui
    // disent la même chose (vide : l'article est seul) ; les clés les reconnaissent.
    r#"
    ALTER TABLE articles ADD COLUMN url_key TEXT;
    ALTER TABLE articles ADD COLUMN title_key TEXT;
    ALTER TABLE articles ADD COLUMN group_id INTEGER;
    CREATE INDEX idx_articles_url_key ON articles(url_key) WHERE url_key IS NOT NULL;
    CREATE INDEX idx_articles_title_key ON articles(title_key) WHERE title_key IS NOT NULL;
    CREATE INDEX idx_articles_group ON articles(group_id, sort_at DESC, id DESC)
        WHERE group_id IS NOT NULL;
    "#,
    // Version 16 : santé des sources. `moved_to` : adresse vers laquelle le site
    // renvoie pour de bon ; `last_article_at` survit au nettoyage des articles.
    r#"
    ALTER TABLE sources ADD COLUMN moved_to TEXT;
    ALTER TABLE sources ADD COLUMN last_article_at INTEGER;
    UPDATE sources SET last_article_at =
        (SELECT max(sort_at) FROM articles WHERE source_id = sources.id);
    CREATE TRIGGER articles_last_at AFTER INSERT ON articles BEGIN
        UPDATE sources SET last_article_at = new.sort_at
        WHERE id = new.source_id
          AND (last_article_at IS NULL OR last_article_at < new.sort_at);
    END;
    "#,
    // Version 17 : règles de tri. Une règle disparaît avec sa source ou sa
    // catégorie : sans cette condition, elle viserait tous les articles.
    r#"
    CREATE TABLE rules (
        id           INTEGER PRIMARY KEY,
        source_id    INTEGER REFERENCES sources(id) ON DELETE CASCADE,
        category_id  INTEGER REFERENCES categories(id) ON DELETE CASCADE,
        word         TEXT,
        whole_word   INTEGER NOT NULL CHECK (whole_word IN (0, 1)),
        min_severity TEXT CHECK (min_severity IN ('low', 'medium', 'high', 'critical')),
        mark_read    INTEGER NOT NULL CHECK (mark_read IN (0, 1)),
        keep         INTEGER NOT NULL CHECK (keep IN (0, 1)),
        notify       INTEGER NOT NULL CHECK (notify IN (0, 1))
    );
    ALTER TABLE articles ADD COLUMN notify_pending INTEGER NOT NULL DEFAULT 0;
    CREATE INDEX idx_articles_notify ON articles(id) WHERE notify_pending = 1;
    "#,
    // Version 18 : article entier. `is_full` : le contenu vient de la page, pas du
    // flux ; `load_full` : la source le demande dès l'ouverture d'un article.
    r#"
    ALTER TABLE articles ADD COLUMN is_full INTEGER NOT NULL DEFAULT 0
        CHECK (is_full IN (0, 1));
    ALTER TABLE sources ADD COLUMN load_full INTEGER NOT NULL DEFAULT 0
        CHECK (load_full IN (0, 1));
    "#,
    // Version 19 : adresse de l'affiche de la série, sur le site d'images d'AniList.
    // Elle part avec la semaine affichée.
    r#"
    ALTER TABLE releases ADD COLUMN cover TEXT;
    "#,
    // Version 20 : une redirection d'un flux en HTTP a pu être injectée par le
    // réseau. `moved_seen_at` : première fois qu'elle a été vue, tant qu'elle
    // n'est pas confirmée ; NULL quand elle peut être proposée. Celles déjà
    // notées pour un flux en HTTP sont oubliées : elles seront revues.
    r#"
    ALTER TABLE sources ADD COLUMN moved_seen_at INTEGER;
    UPDATE sources SET moved_to = NULL WHERE feed_url LIKE 'http://%';
    "#,
    // Version 21 : les vieilles traces d'articles supprimés sont oubliées par
    // date, à chaque nettoyage ; sans index, toute la table était lue.
    r#"
    CREATE INDEX idx_purged_articles_at ON purged_articles(purged_at);
    "#,
    // Version 22 : résumés d'articles gardés, un par article, effacés avec lui ;
    // empreinte de ce qui a été envoyé au modèle, pour ne pas le redemander
    // (TAY-58). Hors de la sauvegarde.
    r#"
    CREATE TABLE article_summaries (
        article_id  INTEGER PRIMARY KEY REFERENCES articles(id) ON DELETE CASCADE,
        provider    TEXT    NOT NULL CHECK (provider IN ('ollama', 'claude')),
        model       TEXT    NOT NULL,
        fingerprint TEXT    NOT NULL,
        text        TEXT    NOT NULL,
        truncated   INTEGER NOT NULL,
        written_at  INTEGER NOT NULL
    );
    CREATE INDEX idx_article_summaries_at ON article_summaries(written_at);
    ALTER TABLE digests ADD COLUMN fingerprint TEXT;
    "#,
    // Version 23 : empreinte du dernier contenu reçu de chaque source ; le même
    // contenu n'est ni analysé ni réécrit (TAY-57).
    r#"
    ALTER TABLE sources ADD COLUMN body_hash TEXT;
    "#,
    // Version 24 : les doublons non lus se comptent sur un index, sans lire
    // les articles (TAY-55).
    r#"
    CREATE INDEX idx_articles_unread_group ON articles(group_id)
        WHERE group_id IS NOT NULL AND is_read = 0;
    "#,
    // Version 25 : le contenu (jusqu'à 512 Ko) dans sa propre table. Placé au
    // milieu des colonnes, il obligeait SQLite à traverser ses pages de
    // débordement pour lire la sévérité, le groupe ou les nouveautés (TAY-54).
    r#"
    CREATE TABLE article_contents (
        article_id INTEGER PRIMARY KEY REFERENCES articles(id) ON DELETE CASCADE,
        content    TEXT    NOT NULL
    );
    INSERT INTO article_contents (article_id, content)
        SELECT id, content FROM articles WHERE content IS NOT NULL;
    ALTER TABLE articles DROP COLUMN content;
    "#,
    // Version 26 : date de la première lecture d'un article, posée seulement
    // par une lecture article par article, pour repérer les sources jamais
    // lues ; et date depuis laquelle elle est notée (TAY-65).
    r#"
    ALTER TABLE articles ADD COLUMN read_at INTEGER;
    INSERT INTO settings (key, value) VALUES ('read_stats_since', CAST(unixepoch() AS TEXT));
    "#,
    // Version 27 : recherches enregistrées, au plus 50, effacées avec la source
    // ou la catégorie qu'elles parcourent (TAY-66). Hors de la sauvegarde.
    r#"
    CREATE TABLE saved_searches (
        id             INTEGER PRIMARY KEY,
        name           TEXT    NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
        search         TEXT    NOT NULL CHECK (length(search) <= 200),
        scope_kind     TEXT    NOT NULL CHECK (scope_kind IN ('all', 'source', 'category', 'kept')),
        scope_id       INTEGER,
        exploited_only INTEGER NOT NULL CHECK (exploited_only IN (0, 1)),
        products_only  INTEGER NOT NULL CHECK (products_only IN (0, 1)),
        created_at     INTEGER NOT NULL
    );
    CREATE TRIGGER saved_searches_source AFTER DELETE ON sources BEGIN
        DELETE FROM saved_searches WHERE scope_kind = 'source' AND scope_id = old.id;
    END;
    CREATE TRIGGER saved_searches_category AFTER DELETE ON categories BEGIN
        DELETE FROM saved_searches WHERE scope_kind = 'category' AND scope_id = old.id;
    END;
    "#,
    // Version 28 : suivi d'un avis qui touche un produit surveillé ; sans
    // valeur, il est à traiter (TAY-68).
    r#"
    ALTER TABLE articles ADD COLUMN triage TEXT CHECK (triage IN ('fixed', 'not_affected'));
    "#,
    // Version 29 : passages surlignés et notes du lecteur (TAY-69). Un article
    // surligné n'est plus nettoyé ; supprimé, il emporte ses surlignages.
    r#"
    CREATE TABLE highlights (
        id          INTEGER PRIMARY KEY,
        article_id  INTEGER NOT NULL REFERENCES articles(id) ON DELETE CASCADE,
        quote       TEXT NOT NULL CHECK (length(quote) BETWEEN 1 AND 2000),
        note        TEXT NOT NULL DEFAULT '' CHECK (length(note) <= 2000),
        created_at  INTEGER NOT NULL
    );
    CREATE INDEX idx_highlights_article ON highlights(article_id, id);
    "#,
    // Version 30 : image de l'article pour l'affichage en cartes (TAY-73),
    // une adresse https seulement ; remplie pour les articles reçus ensuite.
    r#"
    ALTER TABLE articles ADD COLUMN image_url TEXT
        CHECK (image_url IS NULL OR (length(image_url) <= 2048 AND image_url LIKE 'https://%'));
    "#,
    // Version 31 : « Charger l'article entier » rangeait les menus de YouTube à la
    // place du texte d'une vidéo. Ils sont retirés, et les flux de YouTube relus
    // en entier pour donner leur description aux vidéos déjà là (TAY-77).
    r#"
    CREATE TEMP TABLE wrong_videos AS SELECT id FROM articles WHERE is_full = 1 AND (
        url LIKE 'https://www.youtube.com/watch?%' OR url LIKE 'https://www.youtube.com/shorts/%'
        OR url LIKE 'https://www.youtube.com/live/%' OR url LIKE 'https://youtu.be/%');
    DELETE FROM article_contents WHERE article_id IN (SELECT id FROM wrong_videos);
    DELETE FROM articles_fts WHERE rowid IN (SELECT id FROM wrong_videos);
    INSERT INTO articles_fts (rowid, title, summary, body)
        SELECT id, title, coalesce(summary, ''), '' FROM articles
        WHERE id IN (SELECT id FROM wrong_videos);
    UPDATE articles SET is_full = 0 WHERE id IN (SELECT id FROM wrong_videos);
    DROP TABLE wrong_videos;
    UPDATE sources SET body_hash = NULL, etag = NULL, last_modified = NULL
        WHERE feed_url LIKE 'https://www.youtube.com/feeds/%';
    "#,
    // Version 32 : synchronisation entre ordinateurs par un dossier partagé
    // (TAY-79) : l'état commun, et les fichiers des autres déjà lus. Vides tant
    // qu'elle n'est pas activée ; hors de la sauvegarde.
    r#"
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
    "#,
    // Version 33 : lu et gardé partagés entre ordinateurs (TAY-80). Les
    // déclencheurs notent ce qui change ici, seulement une fois la première
    // fusion faite (`sync_joined`).
    r#"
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
    "#,
];

/// Version du schéma que cette version de l'application sait lire.
pub const SCHEMA_VERSION: u32 = MIGRATIONS.len() as u32;

pub(super) fn current_version(conn: &Connection) -> DbResult<u32> {
    Ok(conn.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

/// Amène la base à la dernière version de `migrations`.
pub(super) fn migrate(conn: &mut Connection, migrations: &[&str]) -> DbResult<()> {
    let supported = migrations.len() as u32;
    let found = current_version(conn)?;
    if found > supported {
        return Err(DbError::SchemaTooNew { found, supported });
    }
    for (index, sql) in migrations.iter().enumerate().skip(found as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", index as u32 + 1)?;
        tx.commit()?;
    }
    Ok(())
}
