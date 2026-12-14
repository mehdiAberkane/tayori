//! Import et export OPML.

use std::collections::HashSet;

use serde::Serialize;

use super::opml::{self, ExportFeed, OpmlFeed};
use crate::commands::categories::validate_category_name;
use crate::commands::sources::{validate_feed_url, validate_site_url, validate_title};
use crate::db::{Database, NewSource};
use crate::feeds::clean_text_max;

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
/// depuis l'aperçu). Toutes sont ajoutées, ou aucune en cas d'erreur.
pub fn apply_import(
    db: &mut Database,
    feeds: &[OpmlFeed],
    now: i64,
) -> Result<ImportResult, String> {
    db.atomically(|db| import_all(db, feeds, now))
}

fn import_all(db: &Database, feeds: &[OpmlFeed], now: i64) -> Result<ImportResult, String> {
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
