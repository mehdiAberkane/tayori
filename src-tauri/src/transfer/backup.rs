//! Fichier de sauvegarde complète : format, écriture, lecture.

use serde::{Deserialize, Serialize};

use super::bounded::{self, vec};
use super::opml::MAX_OPML_FEEDS;
use crate::agenda::MAX_REMINDERS;
use crate::alerts::keywords::{KeywordMode, MAX_KEYWORDS};
use crate::alerts::rules::{MAX_RULES, Rule};
use crate::db::{Database, SavedArticle};
use crate::products::Package;
use crate::products::{MAX_PACKAGES_PER_PROJECT, MAX_PRODUCTS, MAX_PROJECTS};

/// Taille maximale d'un fichier de sauvegarde.
pub const MAX_BACKUP_BYTES: usize = 50 * 1024 * 1024;
pub const BACKUP_FORMAT: &str = "tayori-backup";
/// Version 2 : sources de type page suivie (`linkSelector`).
/// Version 3 : contenu des articles gardés (`content`).
pub const BACKUP_VERSION: u32 = 3;
/// Place prise par un contenu en plus de son texte : clé, retrait, virgule.
const CONTENT_OVERHEAD: usize = 32;
/// Au-delà, une sauvegarde est refusée : comme un fichier OPML pour les sources.
/// Les autres listes ont la borne de la saisie, qu'une vraie sauvegarde respecte.
pub const MAX_BACKUP_SOURCES: usize = MAX_OPML_FEEDS;
pub const MAX_BACKUP_CATEGORIES: usize = 1_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupCategory {
    pub name: String,
    pub color: Option<String>,
    #[serde(default)]
    pub notify: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupSource {
    pub feed_url: String,
    pub site_url: Option<String>,
    pub title: String,
    pub category: Option<String>,
    pub refresh_interval_minutes: Option<u32>,
    /// Sélecteur des liens d'articles d'une page suivie (version 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_selector: Option<String>,
    #[serde(default)]
    pub notify: bool,
    /// Articles chargés en entier (absent des sauvegardes plus anciennes).
    #[serde(default)]
    pub load_full: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupKeyword {
    pub word: String,
    pub mode: KeywordMode,
    pub whole_word: bool,
    pub notify: bool,
}

/// Règle de tri. Les numéros de source et de catégorie ne valent que dans une
/// base : `rule` n'en a pas, l'adresse et le nom les remplacent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupRule {
    pub feed_url: Option<String>,
    pub category: Option<String>,
    pub rule: Rule,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupArticle {
    pub feed_url: String,
    pub guid: Option<String>,
    pub url: Option<String>,
    pub title: String,
    pub summary: Option<String>,
    pub published_at: Option<i64>,
    pub received_at: i64,
    pub read: bool,
    pub kept: bool,
    /// Contenu HTML brut, non fiable, des seuls articles gardés (version 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
}

impl From<SavedArticle> for BackupArticle {
    fn from(a: SavedArticle) -> Self {
        Self {
            feed_url: a.feed_url,
            guid: a.guid,
            url: a.url,
            title: a.title,
            summary: a.summary,
            published_at: a.published_at,
            received_at: a.received_at,
            read: a.is_read,
            kept: a.is_kept,
            content: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupSettings {
    pub refresh_interval_minutes: u32,
    pub keep_read_days: u32,
    pub load_images: bool,
    /// Absent des sauvegardes plus anciennes.
    #[serde(default)]
    pub generic_user_agent: bool,
    /// Idem.
    #[serde(default)]
    pub appearance: Option<BackupAppearance>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupAppearance {
    pub palette: String,
    /// En texte : un mode inconnu ne doit pas faire refuser la sauvegarde.
    pub mode: String,
    pub compact: bool,
    /// Absente des sauvegardes plus anciennes. L'image, elle, n'y est pas.
    #[serde(default, rename = "imageStrength")]
    pub image_strength: Option<u8>,
}

/// Fichier de sauvegarde (JSON).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Backup {
    pub format: String,
    pub version: u32,
    pub exported_at: i64,
    pub settings: BackupSettings,
    #[serde(deserialize_with = "vec::<_, _, MAX_BACKUP_CATEGORIES>")]
    pub categories: Vec<BackupCategory>,
    #[serde(deserialize_with = "vec::<_, _, MAX_BACKUP_SOURCES>")]
    pub sources: Vec<BackupSource>,
    /// Articles lus ou gardés : leur état, et de quoi recréer les gardés.
    pub articles: Vec<BackupArticle>,
    /// Mots-clés suivis ou masqués (absents des sauvegardes plus anciennes).
    #[serde(default, deserialize_with = "vec::<_, _, MAX_KEYWORDS>")]
    pub keywords: Vec<BackupKeyword>,
    /// Règles de tri (idem).
    #[serde(default, deserialize_with = "vec::<_, _, MAX_RULES>")]
    pub rules: Vec<BackupRule>,
    /// Produits surveillés et dépendances des projets (idem).
    #[serde(default, deserialize_with = "vec::<_, _, MAX_PRODUCTS>")]
    pub products: Vec<String>,
    #[serde(default, deserialize_with = "vec::<_, _, MAX_PROJECTS>")]
    pub projects: Vec<BackupProject>,
    #[serde(default = "default_true")]
    pub products_notify: bool,
    /// Séries de l'agenda à rappeler (idem).
    #[serde(default, deserialize_with = "vec::<_, _, MAX_REMINDERS>")]
    pub reminders: Vec<BackupReminder>,
    /// Articles gardés écrits sans leur contenu, faute de place ; hors fichier.
    #[serde(skip)]
    pub contents_left_out: usize,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupProject {
    pub name: String,
    pub imported_at: i64,
    #[serde(deserialize_with = "vec::<_, _, MAX_PACKAGES_PER_PROJECT>")]
    pub packages: Vec<BackupPackage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupReminder {
    pub series_id: i64,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupPackage {
    pub ecosystem: String,
    pub name: String,
    pub version: String,
}

impl From<Package> for BackupPackage {
    fn from(p: Package) -> Self {
        Self {
            ecosystem: p.ecosystem,
            name: p.name,
            version: p.version,
        }
    }
}

/// Ajoute le contenu des articles gardés, les plus récents d'abord, tant que le
/// fichier reste sous `max_bytes` : au-delà, il ne pourrait plus être restauré.
/// `ids` suit l'ordre des articles de la sauvegarde.
pub(super) fn add_contents(
    db: &Database,
    backup: &mut Backup,
    ids: &[i64],
    max_bytes: usize,
) -> Result<(), String> {
    let written = serde_json::to_string_pretty(backup).map_err(|e| e.to_string())?;
    let mut room = max_bytes.saturating_sub(written.len());
    drop(written);
    for (article, id) in backup.articles.iter_mut().zip(ids).rev() {
        if !article.kept {
            continue;
        }
        let Some((Some(content), _)) = db.article_content(*id).map_err(|e| e.to_string())? else {
            continue;
        };
        // Taille une fois écrit en JSON : guillemets et sauts de ligne échappés.
        let json = serde_json::to_string(&content).map_err(|e| e.to_string())?;
        let size = json.len() + CONTENT_OVERHEAD;
        if size > room {
            backup.contents_left_out += 1;
            continue;
        }
        room -= size;
        article.content = Some(content);
    }
    Ok(())
}

/// Construit la sauvegarde complète.
pub fn build_backup(db: &Database, now: i64) -> Result<Backup, String> {
    let e = |e: crate::db::DbError| e.to_string();
    let settings = db.settings().map_err(e)?;
    let categories = db.list_categories().map_err(e)?;
    let name_of = |id: Option<i64>| {
        id.and_then(|id| categories.iter().find(|c| c.id == id))
            .map(|c| c.name.clone())
    };
    let followed = db.list_sources().map_err(e)?;
    let rules = db
        .list_rules()
        .map_err(e)?
        .into_iter()
        .map(|rule| BackupRule {
            feed_url: rule
                .source_id
                .and_then(|id| followed.iter().find(|s| s.id == id))
                .map(|s| s.feed_url.clone()),
            category: name_of(rule.category_id),
            rule: Rule {
                id: 0,
                source_id: None,
                category_id: None,
                ..rule
            },
        })
        .collect();
    let sources = followed
        .into_iter()
        .map(|s| BackupSource {
            category: name_of(s.category_id),
            refresh_interval_minutes: s
                .refresh_interval_minutes
                .and_then(|m| u32::try_from(m).ok()),
            feed_url: s.feed_url,
            site_url: s.site_url,
            title: s.title,
            link_selector: s.link_selector,
            notify: s.notify,
            load_full: s.load_full,
        })
        .collect();
    let saved = db.saved_articles().map_err(e)?;
    let ids: Vec<i64> = saved.iter().map(|a| a.id).collect();
    let articles = saved.into_iter().map(BackupArticle::from).collect();
    let watchlist = db.watchlist().map_err(e)?;
    let mut projects = Vec::new();
    for p in watchlist.projects {
        let packages = db.project_packages(p.id).map_err(e)?;
        projects.push(BackupProject {
            name: p.name,
            imported_at: p.imported_at,
            packages: packages.into_iter().map(BackupPackage::from).collect(),
        });
    }
    let appearance = db.appearance().map_err(e)?;
    let mut backup = Backup {
        contents_left_out: 0,
        reminders: db
            .list_reminders()
            .map_err(e)?
            .into_iter()
            .map(|r| BackupReminder {
                series_id: r.series_id,
                title: r.title,
            })
            .collect(),
        rules,
        products: watchlist.products.into_iter().map(|p| p.label).collect(),
        projects,
        products_notify: watchlist.notify,
        format: BACKUP_FORMAT.to_owned(),
        version: BACKUP_VERSION,
        exported_at: now,
        settings: BackupSettings {
            refresh_interval_minutes: settings.refresh_interval_minutes,
            keep_read_days: settings.keep_read_days,
            load_images: settings.load_images,
            generic_user_agent: settings.generic_user_agent,
            appearance: Some(BackupAppearance {
                palette: appearance.palette,
                mode: appearance.mode.as_str().to_owned(),
                compact: appearance.compact,
                image_strength: Some(appearance.image_strength),
            }),
        },
        categories: categories
            .into_iter()
            .map(|c| BackupCategory {
                name: c.name,
                color: c.color,
                notify: c.notify,
            })
            .collect(),
        sources,
        articles,
        keywords: db
            .list_keywords()
            .map_err(e)?
            .into_iter()
            .map(|k| BackupKeyword {
                word: k.word,
                mode: k.mode,
                whole_word: k.whole_word,
                notify: k.notify,
            })
            .collect(),
    };
    add_contents(db, &mut backup, &ids, MAX_BACKUP_BYTES)?;
    Ok(backup)
}

/// Lit et vérifie un fichier de sauvegarde.
pub fn parse_backup(bytes: &[u8]) -> Result<Backup, String> {
    if bytes.len() > MAX_BACKUP_BYTES {
        return Err("fichier de sauvegarde trop gros".to_owned());
    }
    let backup: Backup = serde_json::from_slice(bytes).map_err(|e| {
        let message = bounded::message(&e);
        if message.starts_with(bounded::TOO_MANY) {
            format!("sauvegarde refusée : {message}")
        } else {
            "ce fichier n'est pas une sauvegarde Tayori lisible".to_owned()
        }
    })?;
    if backup.format != BACKUP_FORMAT {
        return Err("ce fichier n'est pas une sauvegarde Tayori".to_owned());
    }
    if backup.version > BACKUP_VERSION {
        return Err(
            "sauvegarde faite par une version plus récente de Tayori : mettez l'application à jour"
                .to_owned(),
        );
    }
    Ok(backup)
}
