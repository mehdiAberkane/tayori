//! Éléments partagés : comment les lire dans la base, et comment y écrire ceux
//! des autres ordinateurs, validés comme une saisie.
//!
//! Une source se reconnaît à son adresse, une catégorie à son nom : les numéros
//! de la base ne valent que sur un ordinateur.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::personal;
use crate::commands::categories::{validate_category_name, validate_color};
use crate::commands::settings::validate_interval;
use crate::commands::sources::{
    validate_feed_url, validate_link_selector, validate_site_url, validate_title,
};
use crate::db::{Database, DbError, NewSource, Source, SyncItem};
use crate::transfer::backup::{MAX_BACKUP_CATEGORIES, MAX_BACKUP_SOURCES};

pub const CATEGORY: &str = "category";
pub const SOURCE: &str = "source";
/// Types que cette version partage ; les autres sont laissés de côté.
pub const KINDS: [&str; 9] = [
    CATEGORY,
    SOURCE,
    personal::SETTING,
    personal::KEYWORD,
    personal::RULE,
    personal::REMINDER,
    personal::PRODUCT,
    personal::PROJECT,
    personal::HIGHLIGHT,
];
/// Renommages suivis de suite pour retrouver une catégorie.
const MAX_RENAMES: usize = 10;

/// (type, clé)
pub type Id = (String, String);

/// Élément tel qu'il est dans la base de cet ordinateur.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalItem {
    pub value: Map<String, Value>,
    /// La ligne qui le porte : la même sous un autre nom est un renommage.
    pub row: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct CategoryValue {
    name: String,
    color: Option<String>,
    notify: bool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct SourceValue {
    title: String,
    site_url: Option<String>,
    category: Option<String>,
    link_selector: Option<String>,
    refresh_interval_minutes: Option<u32>,
    notify: bool,
    load_full: bool,
}

/// Valeur d'un élément supprimé.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Deleted {
    /// Son nouveau nom, ou sa nouvelle adresse.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renamed_to: Option<String>,
}

fn text(e: DbError) -> String {
    e.to_string()
}

pub fn to_map(value: &impl Serialize) -> Map<String, Value> {
    match serde_json::to_value(value) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

pub fn parse<T: DeserializeOwned>(json: &str) -> Option<T> {
    serde_json::from_str(json).ok()
}

/// Même règle que l'unicité des noms dans la base : la casse des lettres sans
/// accent ne compte pas.
pub fn category_key(name: &str) -> String {
    name.to_ascii_lowercase()
}

/// Tout ce que cet ordinateur partage, tel que dans sa base.
pub fn collect(db: &Database) -> Result<BTreeMap<Id, LocalItem>, String> {
    let categories = db.list_categories().map_err(text)?;
    let sources = db.list_sources().map_err(text)?;
    let mut items = BTreeMap::new();
    personal::collect(db, &sources, &categories, &mut items)?;
    for s in sources {
        let category = categories.iter().find(|c| Some(c.id) == s.category_id);
        let value = SourceValue {
            category: category.map(|c| c.name.clone()),
            refresh_interval_minutes: interval_of(&s),
            title: s.title,
            site_url: s.site_url,
            link_selector: s.link_selector,
            notify: s.notify,
            load_full: s.load_full,
        };
        let item = LocalItem {
            value: to_map(&value),
            // SQLite redonne le numéro d'une ligne supprimée : la date les distingue.
            row: format!("{}:{}", s.id, s.created_at),
        };
        items.insert((SOURCE.to_owned(), s.feed_url), item);
    }
    for c in categories {
        let key = category_key(&c.name);
        let item = LocalItem {
            row: c.id.to_string(),
            value: to_map(&CategoryValue {
                name: c.name,
                color: c.color,
                notify: c.notify,
            }),
        };
        items.insert((CATEGORY.to_owned(), key), item);
    }
    Ok(items)
}

fn interval_of(source: &Source) -> Option<u32> {
    source
        .refresh_interval_minutes
        .and_then(|m| u32::try_from(m).ok())
}

/// Écrit dans la base les éléments changés ailleurs. `all` : tout l'état commun,
/// pour suivre les renommages. Une valeur refusée est laissée de côté.
pub fn apply(
    db: &mut Database,
    changed: &[SyncItem],
    all: &BTreeMap<Id, SyncItem>,
    now: i64,
) -> Result<(), String> {
    let of = |kind: &'static str, deleted: bool| {
        changed
            .iter()
            .filter(move |i| i.kind == kind && i.deleted == deleted)
    };
    // Les renommages d'abord : les sources restent dans leur catégorie, et les
    // articles avec leur source.
    for item in of(CATEGORY, true) {
        rename_category(db, item, all)?;
    }
    for item in of(CATEGORY, false) {
        write_category(db, item)?;
    }
    for item in of(SOURCE, true) {
        rename_source(db, item)?;
    }
    for item in of(SOURCE, false) {
        write_source(db, item, all, now)?;
    }
    for item in of(SOURCE, true) {
        if let Some(id) = db.source_id_by_feed_url(&item.key).map_err(text)? {
            db.delete_source(id).map_err(text)?;
        }
    }
    for item in of(CATEGORY, true) {
        if let Some(id) = db.category_id_by_name(&item.key).map_err(text)? {
            db.delete_category(id).map_err(text)?;
        }
    }
    if changed
        .iter()
        .any(|i| i.kind != CATEGORY && i.kind != SOURCE)
    {
        personal::apply(db, changed, &collect(db)?, now)?;
    }
    Ok(())
}

fn renamed_to(item: &SyncItem) -> Option<String> {
    parse::<Deleted>(&item.value)?.renamed_to
}

fn rename_category(
    db: &Database,
    item: &SyncItem,
    all: &BTreeMap<Id, SyncItem>,
) -> Result<(), String> {
    let Some(new) = renamed_to(item).and_then(|n| current_category(&n, all)) else {
        return Ok(());
    };
    let Some(old_id) = db.category_id_by_name(&item.key).map_err(text)? else {
        return Ok(());
    };
    match db.category_id_by_name(&new).map_err(text)? {
        // Les deux existent ici : les sources passent dans la nouvelle.
        Some(new_id) if new_id != old_id => db.move_category_sources(old_id, new_id).map_err(text),
        Some(_) => Ok(()),
        None => db.rename_category(old_id, &new).map(|_| ()).map_err(text),
    }
}

/// Nom actuel d'une catégorie citée par un autre ordinateur : elle a pu être
/// renommée ou supprimée depuis.
fn current_category(name: &str, all: &BTreeMap<Id, SyncItem>) -> Option<String> {
    let mut name = validate_category_name(name).ok()?;
    for _ in 0..MAX_RENAMES {
        match all.get(&(CATEGORY.to_owned(), category_key(&name))) {
            Some(item) if item.deleted => {
                name = validate_category_name(&renamed_to(item)?).ok()?;
            }
            _ => return Some(name),
        }
    }
    None
}

fn write_category(db: &Database, item: &SyncItem) -> Result<(), String> {
    let Some(value) = parse::<CategoryValue>(&item.value) else {
        return Ok(());
    };
    let Ok(name) = validate_category_name(&value.name) else {
        return Ok(());
    };
    // Le nom et la clé disent la même chose, sinon l'élément est faux.
    if category_key(&name) != item.key {
        return Ok(());
    }
    let color = validate_color(value.color.as_deref()).ok().flatten();
    let id = match db.category_id_by_name(&name).map_err(text)? {
        Some(id) => {
            db.rename_category(id, &name).map_err(text)?;
            db.set_category_color(id, color.as_deref()).map_err(text)?;
            id
        }
        None if db.list_categories().map_err(text)?.len() >= MAX_BACKUP_CATEGORIES => return Ok(()),
        None => db.insert_category(&name, color.as_deref()).map_err(text)?,
    };
    db.set_category_notify(id, value.notify).map_err(text)?;
    Ok(())
}

fn rename_source(db: &Database, item: &SyncItem) -> Result<(), String> {
    let Some(new) = renamed_to(item).and_then(|u| validate_feed_url(&u).ok()) else {
        return Ok(());
    };
    if let Some(id) = db.source_id_by_feed_url(&item.key).map_err(text)?
        && db
            .source_id_by_feed_url(new.as_str())
            .map_err(text)?
            .is_none()
    {
        db.set_feed_url(id, new.as_str()).map_err(text)?;
    }
    Ok(())
}

fn write_source(
    db: &Database,
    item: &SyncItem,
    all: &BTreeMap<Id, SyncItem>,
    now: i64,
) -> Result<(), String> {
    let (Some(value), Ok(url)) = (
        parse::<SourceValue>(&item.value),
        validate_feed_url(&item.key),
    ) else {
        return Ok(());
    };
    // Un sélecteur invalide : la source est écartée, pas changée en flux.
    let Ok(link_selector) = validate_link_selector(value.link_selector.as_deref()) else {
        return Ok(());
    };
    if url.as_str() != item.key {
        return Ok(());
    }
    let category_id = match value
        .category
        .as_deref()
        .and_then(|name| current_category(name, all))
    {
        Some(name) => Some(db.find_or_create_category(&name, None).map_err(text)?.0),
        None => None,
    };
    let title = validate_title(&value.title).unwrap_or_else(|_| "Source".to_owned());
    let id = match db.source_id_by_feed_url(&item.key).map_err(text)? {
        Some(id) => {
            db.rename_source(id, &title).map_err(text)?;
            db.set_source_category(id, category_id).map_err(text)?;
            id
        }
        None if db.source_ids().map_err(text)?.len() >= MAX_BACKUP_SOURCES => return Ok(()),
        None => db
            .insert_source(
                &NewSource {
                    feed_url: item.key.clone(),
                    site_url: validate_site_url(value.site_url.as_deref()),
                    title,
                    category_id,
                    link_selector,
                },
                now,
            )
            .map_err(text)?,
    };
    let interval = value
        .refresh_interval_minutes
        .and_then(|m| validate_interval(m).ok());
    db.set_source_interval(id, interval).map_err(text)?;
    db.set_source_notify(id, value.notify).map_err(text)?;
    db.set_source_load_full(id, value.load_full).map_err(text)?;
    Ok(())
}
