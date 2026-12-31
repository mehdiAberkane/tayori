//! Le reste de ce qui est à l'utilisateur (TAY-81) : réglages généraux,
//! mots-clés, règles de tri, rappels, produits et projets, surlignages.
//!
//! Une règle ou un surlignage n'a pas de nom : sa clé est l'empreinte de ce qu'il
//! contient. En changer revient à supprimer l'ancien et ajouter le nouveau.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use super::items::{Id, LocalItem, category_key, parse, to_map};
use super::text;
use crate::alerts::keywords::{KeywordMode, MAX_KEYWORDS, validate_word};
use crate::alerts::rules::Rule;
use crate::commands::settings::{validate_interval, validate_keep_read_days};
use crate::commands::{highlights, rules};
use crate::db::{Category, Database, Reminder, Source, SyncItem};
use crate::feeds::clean_text_max;
use crate::fingerprint::fnv1a;
use crate::products::{MAX_PRODUCTS, product_name, validate_product};

pub const SETTING: &str = "setting";
pub const KEYWORD: &str = "keyword";
pub const RULE: &str = "rule";
pub const REMINDER: &str = "reminder";
pub const PRODUCT: &str = "product";
/// Le nom et la date d'un projet ; ses dépendances sont dans le second fichier.
pub const PROJECT: &str = "project";
pub const HIGHLIGHT: &str = "highlight";

const INTERVAL: &str = "refreshIntervalMinutes";
const KEEP_READ: &str = "keepReadDays";
const LOAD_IMAGES: &str = "loadImages";

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct SettingValue {
    value: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeywordValue {
    word: String,
    mode: KeywordMode,
    #[serde(default)]
    whole_word: bool,
    #[serde(default)]
    notify: bool,
}

/// Règle, avec l'adresse et le nom à la place des numéros.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RuleValue {
    feed: Option<String>,
    category: Option<String>,
    rule: Rule,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Titled {
    title: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectValue {
    pub name: String,
    pub imported_at: i64,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightValue {
    pub feed: String,
    /// Empreinte de l'article dans sa source.
    pub article: String,
    pub quote: String,
    #[serde(default)]
    pub note: String,
    pub created_at: i64,
}

impl HighlightValue {
    /// Sans l'adresse de la source, qui peut changer.
    fn key(&self) -> String {
        let created_at = self.created_at.to_string();
        fnv1a([&self.article, &self.quote, &created_at].map(|s| s.as_bytes()))
    }
}

fn rule_key(feed: Option<&str>, category: Option<&str>, rule: &Rule) -> String {
    let category = category.map(category_key);
    let severity = rule.min_severity.map_or("", |s| s.as_str());
    let flags = [rule.whole_word, rule.mark_read, rule.keep, rule.notify];
    let flags: String = flags.iter().map(|f| if *f { '1' } else { '0' }).collect();
    fnv1a(
        [
            feed.unwrap_or(""),
            category.as_deref().unwrap_or(""),
            rule.word.as_deref().unwrap_or(""),
            severity,
            &flags,
        ]
        .map(str::as_bytes),
    )
}

/// Ajoute à `items` tout ce que ce module partage.
pub fn collect(
    db: &Database,
    sources: &[Source],
    categories: &[Category],
    items: &mut BTreeMap<Id, LocalItem>,
) -> Result<(), String> {
    let mut add = |kind: &str, key: String, row: String, value| {
        items.insert((kind.to_owned(), key), LocalItem { value, row });
    };
    let settings = db.settings().map_err(text)?;
    for (key, value) in [
        (INTERVAL, settings.refresh_interval_minutes),
        (KEEP_READ, settings.keep_read_days),
        (LOAD_IMAGES, u32::from(settings.load_images)),
    ] {
        let value = to_map(&SettingValue { value });
        add(SETTING, key.to_owned(), String::new(), value);
    }
    for k in db.list_keywords().map_err(text)? {
        let value = KeywordValue {
            word: k.word,
            mode: k.mode,
            whole_word: k.whole_word,
            notify: k.notify,
        };
        let key = keyword_key(value.mode, &value.word);
        add(KEYWORD, key, k.id.to_string(), to_map(&value));
    }
    for rule in db.list_rules().map_err(text)? {
        let row = rule.id.to_string();
        let feed = rule
            .source_id
            .and_then(|id| sources.iter().find(|s| s.id == id))
            .map(|s| s.feed_url.clone());
        let category = rule
            .category_id
            .and_then(|id| categories.iter().find(|c| c.id == id))
            .map(|c| c.name.clone());
        let rule = Rule {
            id: 0,
            source_id: None,
            category_id: None,
            ..rule
        };
        let key = rule_key(feed.as_deref(), category.as_deref(), &rule);
        let value = RuleValue {
            feed,
            category,
            rule,
        };
        add(RULE, key, row, to_map(&value));
    }
    for r in db.list_reminders().map_err(text)? {
        let id = r.series_id.to_string();
        add(REMINDER, id.clone(), id, to_map(&Titled { title: r.title }));
    }
    let watchlist = db.watchlist().map_err(text)?;
    for p in watchlist.products {
        let key = product_name(&p.label);
        let value = to_map(&Titled { title: p.label });
        add(PRODUCT, key, p.id.to_string(), value);
    }
    for p in watchlist.projects {
        let value = to_map(&ProjectValue {
            name: p.name.clone(),
            imported_at: p.imported_at,
        });
        add(PROJECT, p.name, p.id.to_string(), value);
    }
    for (id, value) in highlights_of(db, sources)? {
        add(HIGHLIGHT, value.key(), id.to_string(), to_map(&value));
    }
    Ok(())
}

fn keyword_key(mode: KeywordMode, word: &str) -> String {
    format!("{}:{word}", mode.as_db())
}

fn highlights_of(db: &Database, sources: &[Source]) -> Result<Vec<(i64, HighlightValue)>, String> {
    let entries = db.sync_highlights().map_err(text)?;
    let values = entries.into_iter().filter_map(|(source_id, article, h)| {
        let source = sources.iter().find(|s| s.id == source_id)?;
        let value = HighlightValue {
            feed: source.feed_url.clone(),
            article,
            quote: h.quote,
            note: h.note,
            created_at: h.created_at,
        };
        Some((h.id, value))
    });
    Ok(values.collect())
}

/// Écrit dans la base ce qui a changé ailleurs. `here` : ce qu'elle contient, une
/// fois les sources et les catégories à jour. Les règles et les surlignages
/// nouveaux attendent `attach` ; les dépendances d'un projet, le second fichier.
pub fn apply(
    db: &mut Database,
    changed: &[SyncItem],
    here: &BTreeMap<Id, LocalItem>,
    now: i64,
) -> Result<(), String> {
    // Les suppressions d'abord : elles font de la place sous les bornes.
    for item in changed.iter().filter(|i| i.deleted) {
        if let Some(local) = here.get(&(item.kind.clone(), item.key.clone())) {
            delete(db, &item.kind, &local.row)?;
        }
    }
    for item in changed.iter().filter(|i| !i.deleted) {
        let local = here.get(&(item.kind.clone(), item.key.clone()));
        match item.kind.as_str() {
            SETTING => write_setting(db, item)?,
            KEYWORD => write_keyword(db, item, local)?,
            REMINDER => write_reminder(db, item, now)?,
            PRODUCT => write_product(db, item, local)?,
            HIGHLIGHT => write_note(db, item, local)?,
            _ => {}
        }
    }
    Ok(())
}

fn delete(db: &Database, kind: &str, row: &str) -> Result<(), String> {
    let Ok(id) = row.parse::<i64>() else {
        return Ok(());
    };
    match kind {
        KEYWORD => db.delete_keyword(id).map(drop),
        RULE => db.delete_rule(id).map(drop),
        REMINDER => db.delete_reminder(id),
        PRODUCT => db.delete_product(id).map(drop),
        PROJECT => db.delete_project(id).map(drop),
        HIGHLIGHT => db.delete_highlight(id).map(drop),
        _ => Ok(()),
    }
    .map_err(text)
}

fn write_setting(db: &Database, item: &SyncItem) -> Result<(), String> {
    let Some(SettingValue { value }) = parse(&item.value) else {
        return Ok(());
    };
    let mut settings = db.settings().map_err(text)?;
    match item.key.as_str() {
        INTERVAL if validate_interval(value).is_ok() => settings.refresh_interval_minutes = value,
        KEEP_READ if validate_keep_read_days(value).is_ok() => settings.keep_read_days = value,
        LOAD_IMAGES => settings.load_images = value != 0,
        _ => return Ok(()),
    }
    db.save_settings(&settings).map_err(text)
}

fn write_keyword(db: &Database, item: &SyncItem, local: Option<&LocalItem>) -> Result<(), String> {
    let Some(k) = parse::<KeywordValue>(&item.value) else {
        return Ok(());
    };
    // La clé et la valeur disent la même chose, sinon l'élément est faux.
    if validate_word(&k.word).as_ref() != Ok(&k.word) || keyword_key(k.mode, &k.word) != item.key {
        return Ok(());
    }
    if let Some(local) = local {
        delete(db, KEYWORD, &local.row)?;
    }
    if db.count_keywords().map_err(text)? < MAX_KEYWORDS {
        db.insert_keyword(&k.word, k.mode, k.whole_word, k.notify)
            .map_err(text)?;
    }
    Ok(())
}

fn write_reminder(db: &Database, item: &SyncItem, now: i64) -> Result<(), String> {
    let (Some(value), Ok(series_id)) = (parse::<Titled>(&item.value), item.key.parse::<i64>())
    else {
        return Ok(());
    };
    let title = clean_text_max(&value.title, 200);
    if series_id <= 0 || series_id.to_string() != item.key || title.is_empty() {
        return Ok(());
    }
    // Refusé si le nombre de rappels est atteint.
    db.add_reminder(&Reminder { series_id, title }, now)
        .map_err(text)?;
    Ok(())
}

fn write_product(db: &Database, item: &SyncItem, local: Option<&LocalItem>) -> Result<(), String> {
    let label = parse::<Titled>(&item.value).and_then(|v| validate_product(&v.title).ok());
    let Some(label) = label.filter(|l| product_name(l) == item.key) else {
        return Ok(());
    };
    if let Some(local) = local {
        delete(db, PRODUCT, &local.row)?;
    }
    if db.watchlist().map_err(text)?.products.len() < MAX_PRODUCTS {
        db.add_product(&label).map_err(text)?;
    }
    Ok(())
}

fn write_note(db: &Database, item: &SyncItem, local: Option<&LocalItem>) -> Result<(), String> {
    if let Some(value) = valid_highlight(item)
        && let Some(Ok(id)) = local.map(|l| l.row.parse::<i64>())
    {
        db.set_highlight_note(id, &value.note).map_err(text)?;
    }
    Ok(())
}

/// Surlignage reçu, dans les bornes de la saisie et cohérent avec sa clé.
pub fn valid_highlight(item: &SyncItem) -> Option<HighlightValue> {
    let value = parse::<HighlightValue>(&item.value)?;
    let clean = highlights::validate_quote(&value.quote) == Ok(value.quote.as_str())
        && highlights::validate_note(&value.note) == Ok(value.note.as_str())
        && value.created_at >= 0;
    (clean && value.key() == item.key).then_some(value)
}

/// Ajoute les règles et les surlignages connus mais absents d'ici : nouveaux, ou
/// qui attendaient leur source ou leur article. Rend le nombre d'ajouts.
pub fn attach(
    db: &Database,
    all: &BTreeMap<Id, SyncItem>,
    here: &BTreeMap<Id, LocalItem>,
) -> Result<usize, String> {
    let waiting = |kind: &'static str| {
        all.iter()
            .filter(move |(id, item)| id.0 == kind && !item.deleted && !here.contains_key(*id))
            .map(|(_, item)| item)
    };
    let mut added = 0;
    for item in waiting(RULE) {
        added += usize::from(add_rule(db, item)?);
    }
    // Articles des sources concernées, lus une seule fois.
    let mut articles: HashMap<i64, HashMap<String, i64>> = HashMap::new();
    for item in waiting(HIGHLIGHT) {
        let Some(value) = valid_highlight(item) else {
            continue;
        };
        let Some(source_id) = db.source_id_by_feed_url(&value.feed).map_err(text)? else {
            continue;
        };
        if let std::collections::hash_map::Entry::Vacant(new) = articles.entry(source_id) {
            let list = db.marked_articles(source_id, 0).map_err(text)?;
            new.insert(list.into_iter().map(|a| (a.key, a.id)).collect());
        }
        if let Some(&article_id) = articles[&source_id].get(&value.article) {
            // `None` : une borne est atteinte.
            let done = db
                .add_highlight(article_id, &value.quote, &value.note, value.created_at)
                .map_err(text)?;
            added += usize::from(done.is_some());
        }
    }
    Ok(added)
}

fn add_rule(db: &Database, item: &SyncItem) -> Result<bool, String> {
    let Some(value) = parse::<RuleValue>(&item.value) else {
        return Ok(false);
    };
    let source_id = match &value.feed {
        Some(url) => db.source_id_by_feed_url(url).map_err(text)?,
        None => None,
    };
    let category_id = match &value.category {
        Some(name) => db.category_id_by_name(name).map_err(text)?,
        None => None,
    };
    // Sans sa source ou sa catégorie, la règle viserait tous les articles.
    if (value.feed.is_some() && source_id.is_none())
        || (value.category.is_some() && category_id.is_none())
    {
        return Ok(false);
    }
    let Ok(rule) = (Rule {
        source_id,
        category_id,
        ..value.rule
    })
    .validated() else {
        return Ok(false);
    };
    let key = rule_key(value.feed.as_deref(), value.category.as_deref(), &rule);
    // Refusée si le nombre de règles est atteint.
    Ok(key == item.key && rules::save(db, rule).unwrap_or(false))
}
