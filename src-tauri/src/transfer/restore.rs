//! Restauration d'une sauvegarde : tout y est validé comme une saisie.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::Serialize;

use super::backup::{Backup, BackupArticle};
use crate::agenda::MAX_REMINDERS;
use crate::alerts::keywords::{MAX_KEYWORDS, validate_word};
use crate::alerts::rules::{MAX_RULES, Rule};
use crate::commands::categories::{validate_category_name, validate_color};
use crate::commands::rules;
use crate::commands::settings::{validate_interval, validate_keep_read_days};
use crate::commands::sources::{
    validate_feed_url, validate_link_selector, validate_site_url, validate_title,
};
use crate::db::{
    Appearance, Database, FULL_STRENGTH, MAX_ARTICLES_PER_SOURCE, NewArticle, NewSource, Reminder,
    Settings, ThemeMode,
};
use crate::feeds::{MAX_CONTENT_BYTES, clean_text_max, truncate_bytes};
use crate::products::{
    MAX_PACKAGES_PER_PROJECT, MAX_PRODUCTS, MAX_PROJECTS, Package, sbom, validate_product,
};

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
    /// Articles au-delà de `MAX_ARTICLES_PER_SOURCE` pour leur source : écartés.
    pub articles_left_out: usize,
}

/// Articles à restaurer, dans l'ordre de la sauvegarde : `MAX_ARTICLES_PER_SOURCE`
/// au plus par source, les gardés d'abord (TAY-48). Les gardés échappent à la
/// purge : sans cette borne, une sauvegarde en ferait écrire sans limite.
/// Rend aussi le nombre d'articles écartés par cette borne.
fn restorable(articles: &[BackupArticle]) -> (Vec<&BackupArticle>, usize) {
    let max = MAX_ARTICLES_PER_SOURCE as usize;
    let feeds: Vec<Option<String>> = articles
        .iter()
        .map(|a| validate_feed_url(&a.feed_url).ok().map(String::from))
        .collect();
    let mut per_source: HashMap<&str, usize> = HashMap::new();
    let mut chosen = vec![false; articles.len()];
    let mut left_out = 0;
    for kept in [true, false] {
        for (i, _) in articles.iter().enumerate().filter(|(_, a)| a.kept == kept) {
            let Some(feed) = &feeds[i] else { continue };
            let count = per_source.entry(feed).or_default();
            if *count < max {
                *count += 1;
                chosen[i] = true;
            } else {
                left_out += 1;
            }
        }
    }
    let chosen = articles
        .iter()
        .zip(chosen)
        .filter(|(_, c)| *c)
        .map(|(a, _)| a);
    (chosen.collect(), left_out)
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
    let (articles, left_out) = restorable(&backup.articles);
    p.read_articles = articles.iter().filter(|a| a.read).count();
    p.kept_articles = articles.iter().filter(|a| a.kept).count();
    p.articles_left_out = left_out;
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
/// Tout est écrit, ou rien en cas d'erreur.
pub fn apply_restore(
    db: &mut Database,
    backup: &Backup,
    now: i64,
) -> Result<RestoreResult, String> {
    db.atomically(|db| restore_all(db, backup, now))
}

fn restore_all(db: &mut Database, backup: &Backup, now: i64) -> Result<RestoreResult, String> {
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

    if let Some(a) = &backup.settings.appearance {
        let appearance = Appearance::new(
            &a.palette,
            ThemeMode::parse(&a.mode),
            a.compact,
            a.image_strength.unwrap_or(FULL_STRENGTH),
        );
        db.save_appearance(&appearance).map_err(e)?;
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
        if s.load_full {
            db.set_source_load_full(id, true).map_err(e)?;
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

    restore_rules(db, backup)?;
    restore_products(db, backup, now)?;
    // L'agenda lui-même n'est pas activé : il fait des demandes à un site.
    for r in backup.reminders.iter().take(MAX_REMINDERS) {
        let title = clean_text_max(&r.title, 200);
        if r.series_id > 0 && !title.is_empty() {
            let series_id = r.series_id;
            db.add_reminder(&Reminder { series_id, title }, now)
                .map_err(e)?;
        }
    }

    for a in restorable(&backup.articles).0 {
        let Ok(feed) = validate_feed_url(&a.feed_url) else {
            continue;
        };
        let Some(source_id) = db.source_id_by_feed_url(feed.as_str()).map_err(e)? else {
            continue;
        };
        let mut article = saved_article(a);
        if !a.kept {
            article.content = None;
        }
        if db
            .restore_article(source_id, &article, a.received_at.min(now), a.read, a.kept)
            .map_err(e)?
        {
            result.articles_restored += 1;
        }
    }
    Ok(result)
}

/// Article d'un fichier, prêt à être inséré.
pub(crate) fn saved_article(a: &BackupArticle) -> NewArticle {
    // Même filtrage qu'à la lecture d'un flux : texte brut, liens http(s).
    NewArticle {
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
        // Borné comme celui d'un flux ; nettoyé, comme lui, à l'ouverture.
        content: a
            .content
            .clone()
            .map(|c| truncate_bytes(c, MAX_CONTENT_BYTES)),
        image: None,
        advisory: None,
        affected: Vec::new(),
    }
}

/// Règles de tri : validées comme une saisie. Une règle dont la source ou la
/// catégorie manque est écartée : sans elle, la règle viserait tous les articles.
fn restore_rules(db: &Database, backup: &Backup) -> Result<(), String> {
    let e = |e: crate::db::DbError| e.to_string();
    let categories = db.list_categories().map_err(e)?;
    for r in backup.rules.iter().take(MAX_RULES) {
        let source_id = match &r.feed_url {
            Some(url) => db.source_id_by_feed_url(url).map_err(e)?,
            None => None,
        };
        let category_id = r.category.as_ref().and_then(|name| {
            let name = name.to_lowercase();
            let found = categories.iter().find(|c| c.name.to_lowercase() == name);
            found.map(|c| c.id)
        });
        let missing = (r.feed_url.is_some() && source_id.is_none())
            || (r.category.is_some() && category_id.is_none());
        let rule = Rule {
            source_id,
            category_id,
            ..r.rule.clone()
        };
        if !missing && rule.clone().validated().is_ok() {
            // Refusée seulement si le nombre de règles est atteint.
            let _ = rules::save(db, rule);
        }
    }
    Ok(())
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
