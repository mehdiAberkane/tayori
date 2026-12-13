//! Import / export OPML et sauvegarde complète. Tout ce qui vient d'un
//! fichier est validé comme une saisie : adresses (http(s), pas d'adresse
//! interne), noms, couleurs, réglages bornés.

pub mod opml;

use std::collections::{BTreeSet, HashSet};
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::alerts::keywords::{KeywordMode, MAX_KEYWORDS, validate_word};
use crate::commands::{
    validate_category_name, validate_color, validate_feed_url, validate_interval,
    validate_keep_read_days, validate_link_selector, validate_site_url, validate_title,
};
use crate::db::{Database, NewArticle, NewSource, Settings};
use crate::feeds::clean_text_max;
use crate::products::{
    MAX_PACKAGES_PER_PROJECT, MAX_PRODUCTS, MAX_PROJECTS, Package, sbom, validate_product,
};
use opml::{ExportFeed, OpmlFeed};

/// Taille maximale d'un fichier de sauvegarde.
pub const MAX_BACKUP_BYTES: usize = 50 * 1024 * 1024;
pub const BACKUP_FORMAT: &str = "tayori-backup";
/// Version 2 : sources de type page suivie (`linkSelector`).
pub const BACKUP_VERSION: u32 = 2;

/// Lit un fichier choisi par l'utilisateur, sans dépasser `max` octets.
pub fn read_capped(path: &Path, max: usize) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("lecture impossible : {e}"))?;
    let mut bytes = Vec::new();
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("lecture impossible : {e}"))?;
    if bytes.len() > max {
        return Err(format!(
            "fichier trop gros (plus de {} Mio)",
            max / 1024 / 1024
        ));
    }
    Ok(bytes)
}

// --- Import OPML -----------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum ImportStatus {
    New,
    Existing,
    Duplicate,
    Invalid { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportItem {
    pub feed_url: String,
    pub title: String,
    pub category: Option<String>,
    #[serde(flatten)]
    pub status: ImportStatus,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    pub items: Vec<ImportItem>,
    pub new_sources: usize,
    pub existing: usize,
    pub invalid: usize,
    /// Catégories qui seront créées.
    pub new_categories: Vec<String>,
}

/// Source prête à être ajoutée.
struct Planned {
    source: NewSource,
    category: Option<String>,
}

fn plan(db: &Database, feeds: &[OpmlFeed]) -> Result<(ImportPreview, Vec<Planned>), String> {
    let known: HashSet<String> = db
        .list_sources()
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|s| s.feed_url)
        .collect();
    let existing_categories: HashSet<String> = db
        .list_categories()
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|c| c.name.to_lowercase())
        .collect();
    let mut seen = HashSet::new();
    let mut preview = ImportPreview::default();
    let mut planned = Vec::new();
    let mut new_categories: Vec<String> = Vec::new();

    for feed in feeds {
        let category = feed
            .category
            .as_deref()
            .and_then(|c| validate_category_name(c).ok());
        let status = match validate_feed_url(&feed.feed_url) {
            Err(reason) => ImportStatus::Invalid { reason },
            Ok(url) => {
                let url = String::from(url);
                if known.contains(&url) {
                    ImportStatus::Existing
                } else if !seen.insert(url.clone()) {
                    ImportStatus::Duplicate
                } else {
                    let host = url::Url::parse(&url)
                        .ok()
                        .and_then(|u| u.host_str().map(str::to_owned))
                        .unwrap_or_default();
                    let title = validate_title(&feed.title)
                        .or_else(|_| validate_title(&host))
                        .unwrap_or_else(|_| "Source".to_owned());
                    if let Some(c) = &category
                        && !existing_categories.contains(&c.to_lowercase())
                        && !new_categories.iter().any(|n| n.eq_ignore_ascii_case(c))
                    {
                        new_categories.push(c.clone());
                    }
                    planned.push(Planned {
                        source: NewSource {
                            feed_url: url,
                            site_url: validate_site_url(feed.site_url.as_deref()),
                            title,
                            category_id: None,
                            link_selector: None,
                        },
                        category: category.clone(),
                    });
                    ImportStatus::New
                }
            }
        };
        match status {
            ImportStatus::New => preview.new_sources += 1,
            ImportStatus::Existing | ImportStatus::Duplicate => preview.existing += 1,
            ImportStatus::Invalid { .. } => preview.invalid += 1,
        }
        preview.items.push(ImportItem {
            feed_url: clean_text_max(&feed.feed_url, 2048),
            title: clean_text_max(&feed.title, 200),
            category,
            status,
        });
    }
    preview.new_categories = new_categories;
    Ok((preview, planned))
}

/// Aperçu d'un import : rien n'est écrit.
pub fn preview_import(db: &Database, feeds: &[OpmlFeed]) -> Result<ImportPreview, String> {
    plan(db, feeds).map(|(preview, _)| preview)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub added: usize,
    pub categories_created: usize,
}

/// Importe les sources nouvelles (le plan est refait : la base a pu changer
/// depuis l'aperçu).
pub fn apply_import(db: &Database, feeds: &[OpmlFeed], now: i64) -> Result<ImportResult, String> {
    let (_, planned) = plan(db, feeds)?;
    let mut result = ImportResult::default();
    for p in planned {
        let category_id = match &p.category {
            Some(name) => {
                let (id, created) = db
                    .find_or_create_category(name, None)
                    .map_err(|e| e.to_string())?;
                result.categories_created += usize::from(created);
                Some(id)
            }
            None => None,
        };
        let source = NewSource {
            category_id,
            ..p.source
        };
        match db.insert_source(&source, now) {
            Ok(_) => result.added += 1,
            // Ajoutée entre-temps : on passe.
            Err(crate::db::DbError::SourceAlreadyExists) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(result)
}

/// Export OPML des flux, rangés par catégorie. Les pages suivies et les
/// bases de vulnérabilités n'y sont pas : l'OPML n'a pas de place pour leur sélecteur, et un lecteur de flux
/// ne saurait pas les lire (la sauvegarde complète les garde).
pub fn export_opml(db: &Database) -> Result<String, String> {
    let sources: Vec<_> = db
        .list_sources()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|s| s.kind == crate::kinds::FEED)
        .collect();
    let categories = db.list_categories().map_err(|e| e.to_string())?;
    fn feed(s: &crate::db::Source) -> ExportFeed<'_> {
        ExportFeed {
            feed_url: &s.feed_url,
            title: &s.title,
            site_url: s.site_url.as_deref(),
        }
    }
    let groups: Vec<(&str, Vec<ExportFeed<'_>>)> = categories
        .iter()
        .map(|c| {
            (
                c.name.as_str(),
                sources
                    .iter()
                    .filter(|s| s.category_id == Some(c.id))
                    .map(feed)
                    .collect(),
            )
        })
        .collect();
    let loose: Vec<ExportFeed<'_>> = sources
        .iter()
        .filter(|s| !categories.iter().any(|c| Some(c.id) == s.category_id))
        .map(feed)
        .collect();
    Ok(opml::write_opml(&groups, &loose))
}

// --- Sauvegarde complète -----------------------------------------------------------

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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupKeyword {
    pub word: String,
    pub mode: KeywordMode,
    pub whole_word: bool,
    pub notify: bool,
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
}

/// Fichier de sauvegarde (JSON).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Backup {
    pub format: String,
    pub version: u32,
    pub exported_at: i64,
    pub settings: BackupSettings,
    pub categories: Vec<BackupCategory>,
    pub sources: Vec<BackupSource>,
    /// Articles lus ou gardés : leur état, et de quoi recréer les gardés.
    pub articles: Vec<BackupArticle>,
    /// Mots-clés suivis ou masqués (absents des sauvegardes plus anciennes).
    #[serde(default)]
    pub keywords: Vec<BackupKeyword>,
    /// Produits surveillés et dépendances des projets (idem).
    #[serde(default)]
    pub products: Vec<String>,
    #[serde(default)]
    pub projects: Vec<BackupProject>,
    #[serde(default = "default_true")]
    pub products_notify: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupProject {
    pub name: String,
    pub imported_at: i64,
    pub packages: Vec<BackupPackage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupPackage {
    pub ecosystem: String,
    pub name: String,
    pub version: String,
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
    let sources = db
        .list_sources()
        .map_err(e)?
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
        })
        .collect();
    let articles = db
        .saved_articles()
        .map_err(e)?
        .into_iter()
        .map(|a| BackupArticle {
            feed_url: a.feed_url,
            guid: a.guid,
            url: a.url,
            title: a.title,
            summary: a.summary,
            published_at: a.published_at,
            received_at: a.received_at,
            read: a.is_read,
            kept: a.is_kept,
        })
        .collect();
    let watchlist = db.watchlist().map_err(e)?;
    let mut projects = Vec::new();
    for p in watchlist.projects {
        let packages = db.project_packages(p.id).map_err(e)?;
        projects.push(BackupProject {
            name: p.name,
            imported_at: p.imported_at,
            packages: packages
                .into_iter()
                .map(|p| BackupPackage {
                    ecosystem: p.ecosystem,
                    name: p.name,
                    version: p.version,
                })
                .collect(),
        });
    }
    Ok(Backup {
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
    })
}

/// Lit et vérifie un fichier de sauvegarde.
pub fn parse_backup(bytes: &[u8]) -> Result<Backup, String> {
    if bytes.len() > MAX_BACKUP_BYTES {
        return Err("fichier de sauvegarde trop gros".to_owned());
    }
    let backup: Backup = serde_json::from_slice(bytes)
        .map_err(|_| "ce fichier n'est pas une sauvegarde Tayori lisible".to_owned())?;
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorePreview {
    pub exported_at: i64,
    pub new_sources: usize,
    pub existing_sources: usize,
    pub invalid_sources: usize,
    pub new_categories: usize,
    pub read_articles: usize,
    pub kept_articles: usize,
}

/// Aperçu d'une restauration : rien n'est écrit.
pub fn preview_restore(db: &Database, backup: &Backup) -> Result<RestorePreview, String> {
    let known: HashSet<String> = db
        .list_sources()
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|s| s.feed_url)
        .collect();
    let categories: HashSet<String> = db
        .list_categories()
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|c| c.name.to_lowercase())
        .collect();
    let mut p = RestorePreview {
        exported_at: backup.exported_at,
        ..RestorePreview::default()
    };
    let mut seen = HashSet::new();
    for s in &backup.sources {
        match validate_feed_url(&s.feed_url) {
            Err(_) => p.invalid_sources += 1,
            Ok(url) if known.contains(url.as_str()) => p.existing_sources += 1,
            Ok(url) => {
                if seen.insert(String::from(url)) {
                    p.new_sources += 1;
                }
            }
        }
    }
    let mut new_cats = HashSet::new();
    for c in &backup.categories {
        if let Ok(name) = validate_category_name(&c.name)
            && !categories.contains(&name.to_lowercase())
        {
            new_cats.insert(name.to_lowercase());
        }
    }
    p.new_categories = new_cats.len();
    p.read_articles = backup.articles.iter().filter(|a| a.read).count();
    p.kept_articles = backup.articles.iter().filter(|a| a.kept).count();
    Ok(p)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreResult {
    pub sources_added: usize,
    pub categories_created: usize,
    pub articles_restored: usize,
}

/// Restaure une sauvegarde en la fusionnant avec la base : rien n'est
/// supprimé, les sources déjà suivies gardent leur nom et leur catégorie.
pub fn apply_restore(
    db: &mut Database,
    backup: &Backup,
    now: i64,
) -> Result<RestoreResult, String> {
    let e = |e: crate::db::DbError| e.to_string();
    let mut result = RestoreResult::default();

    // Réglages : seulement s'ils sont valides.
    if let (Ok(interval), Ok(keep)) = (
        validate_interval(backup.settings.refresh_interval_minutes),
        validate_keep_read_days(backup.settings.keep_read_days),
    ) {
        db.save_settings(&Settings {
            refresh_interval_minutes: interval,
            keep_read_days: keep,
            load_images: backup.settings.load_images,
            generic_user_agent: backup.settings.generic_user_agent,
        })
        .map_err(e)?;
    }

    for c in &backup.categories {
        let Ok(name) = validate_category_name(&c.name) else {
            continue;
        };
        let color = validate_color(c.color.as_deref()).ok().flatten();
        let (id, created) = db
            .find_or_create_category(&name, color.as_deref())
            .map_err(e)?;
        result.categories_created += usize::from(created);
        // Une catégorie déjà là garde son réglage.
        if created && c.notify {
            db.set_category_notify(id, true).map_err(e)?;
        }
    }

    for s in &backup.sources {
        let Ok(url) = validate_feed_url(&s.feed_url) else {
            continue;
        };
        // Un sélecteur invalide : la source est écartée, pas changée en flux.
        let Ok(link_selector) = validate_link_selector(s.link_selector.as_deref()) else {
            continue;
        };
        let url = String::from(url);
        if db.source_id_by_feed_url(&url).map_err(e)?.is_some() {
            continue;
        }
        let category_id = match s.category.as_deref().map(validate_category_name) {
            Some(Ok(name)) => {
                let (id, created) = db.find_or_create_category(&name, None).map_err(e)?;
                result.categories_created += usize::from(created);
                Some(id)
            }
            _ => None,
        };
        let title = validate_title(&s.title).unwrap_or_else(|_| "Source".to_owned());
        let id = db
            .insert_source(
                &NewSource {
                    feed_url: url,
                    site_url: validate_site_url(s.site_url.as_deref()),
                    title,
                    category_id,
                    link_selector,
                },
                now,
            )
            .map_err(e)?;
        if let Some(minutes) = s
            .refresh_interval_minutes
            .and_then(|m| validate_interval(m).ok())
        {
            db.set_source_interval(id, Some(minutes)).map_err(e)?;
        }
        if s.notify {
            db.set_source_notify(id, true).map_err(e)?;
        }
        result.sources_added += 1;
    }

    // Mots-clés : validés comme une saisie ; ceux déjà là sont gardés.
    for k in &backup.keywords {
        if db.count_keywords().map_err(e)? >= MAX_KEYWORDS {
            break;
        }
        let Ok(word) = validate_word(&k.word) else {
            continue;
        };
        match db.insert_keyword(&word, k.mode, k.whole_word, k.notify) {
            Ok(_) | Err(crate::db::DbError::KeywordAlreadyExists) => {}
            Err(err) => return Err(err.to_string()),
        }
    }

    restore_products(db, backup, now)?;

    for a in &backup.articles {
        let Ok(feed) = validate_feed_url(&a.feed_url) else {
            continue;
        };
        let Some(source_id) = db.source_id_by_feed_url(feed.as_str()).map_err(e)? else {
            continue;
        };
        // Même filtrage qu'à la lecture d'un flux : texte brut, liens http(s).
        let article = NewArticle {
            guid: a.guid.as_deref().map(|g| clean_text_max(g, 2048)),
            url: a
                .url
                .as_deref()
                .and_then(|u| url::Url::parse(u).ok())
                .filter(|u| matches!(u.scheme(), "http" | "https"))
                .map(String::from),
            title: clean_text_max(&a.title, 500),
            summary: a.summary.as_deref().map(|s| clean_text_max(s, 500)),
            author: None,
            published_at: a.published_at,
            content: None,
            advisory: None,
            affected: Vec::new(),
        };
        if db
            .restore_article(source_id, &article, a.received_at.min(now), a.read, a.kept)
            .map_err(e)?
        {
            result.articles_restored += 1;
        }
    }
    Ok(result)
}

/// Produits et projets : validés comme une saisie ; ceux déjà là sont gardés.
fn restore_products(db: &mut Database, backup: &Backup, now: i64) -> Result<(), String> {
    let e = |e: crate::db::DbError| e.to_string();
    let known = db.watchlist().map_err(e)?;
    if known.products.is_empty() && known.projects.is_empty() {
        db.set_products_notify(backup.products_notify).map_err(e)?;
    }
    let room = MAX_PRODUCTS.saturating_sub(known.products.len());
    let labels = backup
        .products
        .iter()
        .filter_map(|p| validate_product(p).ok());
    for label in labels.take(room) {
        db.add_product(&label).map_err(e)?;
    }
    let room = MAX_PROJECTS.saturating_sub(known.projects.len());
    for project in backup.projects.iter().take(room) {
        let Some(name) = sbom::project_name(&project.name) else {
            continue;
        };
        if known.projects.iter().any(|p| p.name == name) {
            continue;
        }
        let packages: BTreeSet<Package> = project
            .packages
            .iter()
            .filter_map(|p| Package::new(&p.ecosystem, &p.name, &p.version))
            .take(MAX_PACKAGES_PER_PROJECT)
            .collect();
        if !packages.is_empty() {
            db.save_project(&name, &packages, project.imported_at.min(now))
                .map_err(e)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
