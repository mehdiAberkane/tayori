//! Second fichier de chaque ordinateur : ce qui est trop gros pour être réécrit à
//! chaque lecture. Les articles qu'il a gardés ou surlignés, avec leur contenu, et
//! les dépendances des projets qu'il a importés.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::items::{Id, SOURCE, parse};
use super::marks::{FeedMarks, Marks, kept_mark, marks_of};
use super::own::ToWrite;
use super::personal::{HIGHLIGHT, HighlightValue, PROJECT, ProjectValue, valid_highlight};
use super::{file, text};
use crate::commands::sources::validate_feed_url;
use crate::db::{Database, MarkKind, SyncItem, SyncKey, dedup_key, mark_key};
use crate::fingerprint::fnv1a;
use crate::products::{MAX_PACKAGES_PER_PROJECT, MAX_PROJECTS, Package, sbom};
use crate::transfer::backup::{BackupArticle, BackupPackage};
use crate::transfer::bounded;
use crate::transfer::restore::saved_article;

pub const MAX_CONTENTS_BYTES: usize = 50 * 1024 * 1024;
const MAX_ARTICLES: usize = 5_000;
/// Surlignages cités par article, au plus.
const MAX_CITED: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArticleRecord {
    pub key: String,
    /// Heure à laquelle cet ordinateur l'a gardé ; absent s'il l'a seulement surligné.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<i64>,
    /// Clés de ses surlignages.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "bounded::vec::<_, _, MAX_CITED>"
    )]
    pub highlights: Vec<String>,
    pub article: BackupArticle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRecord {
    pub name: String,
    pub clock: i64,
    pub imported_at: i64,
    #[serde(deserialize_with = "bounded::vec::<_, _, MAX_PACKAGES_PER_PROJECT>")]
    pub packages: Vec<BackupPackage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentsFile {
    pub format: String,
    pub version: u32,
    pub device: String,
    pub name: String,
    #[serde(default, deserialize_with = "bounded::vec::<_, _, MAX_ARTICLES>")]
    pub articles: Vec<ArticleRecord>,
    #[serde(default, deserialize_with = "bounded::vec::<_, _, MAX_PROJECTS>")]
    pub projects: Vec<ProjectRecord>,
}

impl ContentsFile {
    /// Marques « gardé » de ses articles : ce fichier peut arriver avant l'autre.
    pub fn marks(&self) -> Vec<FeedMarks> {
        self.articles
            .iter()
            .filter_map(|r| {
                let mark = kept_mark(&r.key, r.kept?, &self.device);
                let feed = r.article.feed_url.clone();
                Some(FeedMarks {
                    feed,
                    marks: vec![mark],
                })
            })
            .collect()
    }
}

/// Ajoute ici les articles et les projets de ce fichier que l'état commun demande.
/// Rend le nombre d'ajouts, et si tout a pu être traité : sinon, le fichier
/// principal n'est pas encore arrivé, et celui-ci est à relire.
pub fn add(
    db: &mut Database,
    file: &ContentsFile,
    all: &BTreeMap<Id, SyncItem>,
    now: i64,
) -> Result<(usize, bool), String> {
    let (mut added, mut complete) = add_projects(db, file, all)?;
    let known = |kind: &str, key: &str| all.get(&(kind.to_owned(), key.to_owned()));
    let mut marks: Marks = HashMap::new();
    let mut present: HashMap<i64, HashSet<String>> = HashMap::new();
    for record in &file.articles {
        let Ok(feed) = validate_feed_url(&record.article.feed_url) else {
            continue;
        };
        let Some(source_id) = db.source_id_by_feed_url(feed.as_str()).map_err(text)? else {
            complete &= known(SOURCE, feed.as_str()).is_some();
            continue;
        };
        let cited: Vec<_> = record
            .highlights
            .iter()
            .map(|key| known(HIGHLIGHT, key))
            .collect();
        complete &= cited.iter().all(Option::is_some);
        let highlighted = cited.into_iter().flatten().any(|item| {
            !item.deleted
                && valid_highlight(item)
                    .is_some_and(|h| h.feed == feed.as_str() && h.article == record.key)
        });
        let kept = marks_of(db, &mut marks, source_id)?
            .get(&(record.key.clone(), MarkKind::Kept))
            .is_some_and(|m| m.value > 0);
        if !kept && !highlighted {
            continue;
        }
        let keys = match present.entry(source_id) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(new) => {
                let articles = db.marked_articles(source_id, 0).map_err(text)?;
                new.insert(articles.into_iter().map(|a| a.key).collect())
            }
        };
        // Déjà là, le plus souvent : rien à analyser.
        if keys.contains(&record.key) {
            continue;
        }
        let article = saved_article(&record.article);
        let Some(key) = dedup_key(&article).filter(|k| mark_key(k) == record.key) else {
            continue;
        };
        db.forget_purged(source_id, &key).map_err(text)?;
        let last = db.last_article_id().map_err(text)?;
        let received_at = record.article.received_at.clamp(0, now);
        let report = db
            .insert_articles(source_id, std::slice::from_ref(&article), received_at)
            .map_err(text)?;
        if report.inserted > 0 {
            db.apply_sync_marks(source_id, last).map_err(text)?;
            added += 1;
        }
        keys.insert(record.key.clone());
    }
    Ok((added, complete))
}

/// Projets : seulement la version que l'état commun a retenue.
fn add_projects(
    db: &mut Database,
    file: &ContentsFile,
    all: &BTreeMap<Id, SyncItem>,
) -> Result<(usize, bool), String> {
    let (mut added, mut complete) = (0, true);
    for record in &file.projects {
        let item = all.get(&(PROJECT.to_owned(), record.name.clone()));
        let Some(item) = item.filter(|i| i.clock >= record.clock) else {
            complete = false;
            continue;
        };
        if item.deleted
            || (item.clock, &item.device) != (record.clock, &file.device)
            || sbom::project_name(&record.name).as_ref() != Some(&record.name)
        {
            continue;
        }
        let projects = db.watchlist().map_err(text)?.projects;
        let here = projects.iter().find(|p| p.name == record.name);
        if here.is_some_and(|p| p.imported_at == record.imported_at)
            || (here.is_none() && projects.len() >= MAX_PROJECTS)
        {
            continue;
        }
        // Mêmes contrôles qu'un SBOM importé ici.
        let packages: BTreeSet<Package> = record
            .packages
            .iter()
            .filter_map(|p| Package::new(&p.ecosystem, &p.name, &p.version))
            .collect();
        if !packages.is_empty() {
            db.save_project(&record.name, &packages, record.imported_at)
                .map_err(text)?;
            added += 1;
        }
    }
    Ok((added, complete))
}

/// Article à écrire dans notre fichier.
struct Ours {
    id: i64,
    key: String,
    kept: Option<i64>,
    highlights: Vec<String>,
}

/// Prépare notre second fichier ; `None` s'il est à jour.
pub fn prepare(
    db: &Database,
    all: &[SyncItem],
    folder: &Path,
    device: &str,
    computer: &str,
) -> Result<Option<ToWrite>, String> {
    let live = |kind: &'static str| {
        all.iter()
            .filter(move |i| i.kind == kind && !i.deleted && i.device == device)
    };
    // (source, article) → clés des surlignages faits ici.
    let mut highlights: HashMap<(i64, String), Vec<String>> = HashMap::new();
    let mut sources: HashMap<String, Option<i64>> = HashMap::new();
    for item in live(HIGHLIGHT) {
        let Some(value) = parse::<HighlightValue>(&item.value) else {
            continue;
        };
        let source = match sources.entry(value.feed) {
            Entry::Occupied(known) => *known.get(),
            Entry::Vacant(new) => {
                let id = db.source_id_by_feed_url(new.key()).map_err(text)?;
                *new.insert(id)
            }
        };
        if let Some(source_id) = source {
            let keys = highlights.entry((source_id, value.article)).or_default();
            if keys.len() < MAX_CITED {
                keys.push(item.key.clone());
            }
        }
    }
    // Sans lire les contenus : leur taille suffit à voir qu'ils ont changé.
    let mut signature = vec![computer.to_owned()];
    let mut marks: Marks = HashMap::new();
    let mut ours: Vec<Ours> = Vec::new();
    for article in db.shared_articles().map_err(text)? {
        let kept = marks_of(db, &mut marks, article.source_id)?
            .get(&(article.key.clone(), MarkKind::Kept))
            .filter(|m| m.value > 0 && m.device == device)
            .map(|m| m.clock);
        let highlights = highlights
            .remove(&(article.source_id, article.key.clone()))
            .unwrap_or_default();
        if (kept.is_none() && highlights.is_empty()) || ours.len() >= MAX_ARTICLES {
            continue;
        }
        signature.push(format!(
            "{} {} {} {kept:?} {highlights:?}",
            article.source_id, article.key, article.content_bytes
        ));
        ours.push(Ours {
            id: article.id,
            key: article.key,
            kept,
            highlights,
        });
    }
    let projects: Vec<&SyncItem> = live(PROJECT).collect();
    signature.extend(projects.iter().map(|p| format!("{} {}", p.key, p.clock)));
    let signature = fnv1a(signature.iter().map(String::as_bytes));
    let name = file::contents_name(device);
    let exists = folder.join(&name).is_file();
    let same = db.sync_get(SyncKey::OwnContents).map_err(text)?.as_ref() == Some(&signature);
    if (exists && same) || (!exists && ours.is_empty() && projects.is_empty()) {
        return Ok(None);
    }
    let mut file = ContentsFile {
        format: file::FORMAT.to_owned(),
        version: file::VERSION,
        device: device.to_owned(),
        name: computer.to_owned(),
        articles: Vec::new(),
        projects: Vec::new(),
    };
    fill(db, &mut file, ours, &projects)?;
    db.sync_set(SyncKey::OwnContents, &signature)
        .map_err(text)?;
    let bytes = serde_json::to_vec(&file).map_err(|e| e.to_string())?;
    Ok(Some(ToWrite { name, bytes }))
}

fn json_len(value: &impl Serialize) -> usize {
    serde_json::to_vec(value).map_or(usize::MAX, |v| v.len().saturating_add(1))
}

/// Remplit le fichier jusqu'à sa taille maximale : les projets, puis les articles
/// les plus récents.
fn fill(
    db: &Database,
    file: &mut ContentsFile,
    ours: Vec<Ours>,
    projects: &[&SyncItem],
) -> Result<(), String> {
    let mut room = MAX_CONTENTS_BYTES - 4096;
    let here = db.watchlist().map_err(text)?.projects;
    for item in projects {
        let (Some(value), Some(project)) = (
            parse::<ProjectValue>(&item.value),
            here.iter().find(|p| p.name == item.key),
        ) else {
            continue;
        };
        let packages = db.project_packages(project.id).map_err(text)?;
        let record = ProjectRecord {
            name: item.key.clone(),
            clock: item.clock,
            imported_at: value.imported_at,
            packages: packages.into_iter().map(BackupPackage::from).collect(),
        };
        if let Some(left) = room.checked_sub(json_len(&record)) {
            room = left;
            file.projects.push(record);
        }
    }
    for article in ours {
        let Some(saved) = db.saved_article(article.id).map_err(text)? else {
            continue;
        };
        let mut record = ArticleRecord {
            key: article.key,
            kept: article.kept,
            highlights: article.highlights,
            article: BackupArticle::from(saved),
        };
        let content = db.article_content(article.id).map_err(text)?;
        record.article.content = content.and_then(|(content, _)| content);
        if json_len(&record) > room {
            // Sans son contenu : l'autre ordinateur aura au moins l'article.
            record.article.content = None;
        }
        let Some(left) = room.checked_sub(json_len(&record)) else {
            break;
        };
        room = left;
        file.articles.push(record);
    }
    Ok(())
}
