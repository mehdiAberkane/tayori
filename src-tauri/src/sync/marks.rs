//! Articles lus et gardés (TAY-80). Les marques voyagent dans le fichier de chaque
//! ordinateur ; les articles gardés, avec leur contenu, dans un second fichier,
//! réécrit seulement quand ils changent. Seul l'ordinateur qui a gardé l'article
//! l'y met.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::file::{self, MAX_CLOCK, is_device_id};
use super::{ToWrite, items, text};
use crate::commands::sources::validate_feed_url;
use crate::db::{
    Database, KeptArticle, MarkId, MarkKind, MarkValue, MarkedArticle, SyncKey, dedup_key, mark_key,
};
use crate::fingerprint::fnv1a;
use crate::transfer::backup::BackupArticle;
use crate::transfer::bounded;
use crate::transfer::restore::saved_article;

/// Marques gardées en tout : environ 3 Mo dans le fichier.
pub const MAX_MARKS: usize = 40_000;
/// Une lecture est partagée pendant 200 jours : plus que la vie d'un non lu.
const KEEP_READ_MARKS_MS: i64 = 200 * 24 * 3600 * 1000;
pub const MAX_KEPT_FILE_BYTES: usize = 50 * 1024 * 1024;
pub const MAX_KEPT_ARTICLES: usize = 5_000;

/// `[empreinte, état, valeur, heure, ordinateur]` : court, car il y en a beaucoup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileMark(String, u8, u8, i64, String);

impl FileMark {
    fn new((key, kind): MarkId, mark: MarkValue) -> Self {
        Self(key, kind.code(), u8::from(mark.on), mark.clock, mark.device)
    }

    fn checked(self) -> Option<(MarkId, MarkValue)> {
        let Self(key, kind, value, clock, device) = self;
        let kind = MarkKind::from_code(kind)?;
        let valid = is_device_id(&key)
            && value <= 1
            && (1..=MAX_CLOCK).contains(&clock)
            && is_device_id(&device);
        let on = value == 1;
        valid.then_some(((key, kind), MarkValue { on, clock, device }))
    }
}

/// Marques d'une source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeedMarks {
    pub feed: String,
    #[serde(deserialize_with = "bounded::vec::<_, _, MAX_MARKS>")]
    pub marks: Vec<FileMark>,
}

/// Article gardé, dans le second fichier.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeptRecord {
    pub key: String,
    pub clock: i64,
    pub article: BackupArticle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptFile {
    pub format: String,
    pub version: u32,
    pub device: String,
    pub name: String,
    #[serde(deserialize_with = "bounded::vec::<_, _, MAX_KEPT_ARTICLES>")]
    pub articles: Vec<KeptRecord>,
}

/// Marques par source, chargées une seule fois.
type Marks = HashMap<i64, HashMap<MarkId, MarkValue>>;

fn marks_of<'a>(
    db: &Database,
    loaded: &'a mut Marks,
    source_id: i64,
) -> Result<&'a HashMap<MarkId, MarkValue>, String> {
    Ok(match loaded.entry(source_id) {
        Entry::Occupied(known) => known.into_mut(),
        Entry::Vacant(new) => new.insert(db.sync_marks_of(source_id).map_err(text)?),
    })
}

/// Prend en compte ce qui a été lu ou gardé ici depuis le dernier passage.
pub fn fold(db: &Database, device: &str) -> Result<(), String> {
    let touched = db.sync_touched().map_err(text)?;
    if touched.is_empty() {
        return Ok(());
    }
    let mut known: Marks = HashMap::new();
    for t in touched {
        let before = marks_of(db, &mut known, t.source_id)?.get(&t.id);
        // Lu puis remis en non lu entre deux passages, par exemple.
        if before.is_some_and(|m| m.on == t.on) {
            continue;
        }
        let mark = MarkValue {
            on: t.on,
            clock: after(before, t.at),
            device: device.to_owned(),
        };
        db.save_sync_mark(t.source_id, &t.id, &mark).map_err(text)?;
    }
    db.clear_sync_touched().map_err(text)
}

/// Heure d'un changement : toujours après celui qu'il remplace.
fn after(before: Option<&MarkValue>, at: i64) -> i64 {
    at.max(before.map_or(0, |m| m.clock + 1))
        .clamp(1, MAX_CLOCK)
}

fn source_of(db: &Database, feed: &str) -> Result<Option<i64>, String> {
    db.source_id_by_feed_url(feed).map_err(text)
}

/// Fusionne les marques reçues ; rend le nombre d'articles changés ici. À la
/// première fusion, un article lu ou gardé ici le reste.
pub fn merge(
    db: &Database,
    received: Vec<FeedMarks>,
    device: &str,
    joining: bool,
    now_ms: i64,
) -> Result<usize, String> {
    let mut by_source: BTreeMap<i64, HashMap<MarkId, MarkValue>> = BTreeMap::new();
    for FeedMarks { feed, marks } in received {
        // Une source supprimée ou refusée : ses marques ne servent à rien.
        let Some(source_id) = source_of(db, &feed)? else {
            continue;
        };
        let best = by_source.entry(source_id).or_default();
        for (id, mark) in marks.into_iter().filter_map(FileMark::checked) {
            let known = best.get(&id);
            if known.is_none_or(|k| (k.clock, &k.device) < (mark.clock, &mark.device)) {
                best.insert(id, mark);
            }
        }
    }
    let mut changed = 0;
    for (source_id, received) in by_source {
        changed += merge_source(db, source_id, received, device, joining)?;
    }
    if joining {
        for source_id in db.source_ids().map_err(text)? {
            add_all(db, source_id, device)?;
        }
    }
    db.trim_sync_marks(now_ms.saturating_sub(KEEP_READ_MARKS_MS), MAX_MARKS)
        .map_err(text)?;
    Ok(changed)
}

fn merge_source(
    db: &Database,
    source_id: i64,
    received: HashMap<MarkId, MarkValue>,
    device: &str,
    joining: bool,
) -> Result<usize, String> {
    let known = db.sync_marks_of(source_id).map_err(text)?;
    let newer: Vec<(MarkId, MarkValue)> = received
        .into_iter()
        .filter(|(id, m)| {
            known
                .get(id)
                .is_none_or(|k| (k.clock, &k.device) < (m.clock, &m.device))
        })
        .collect();
    if newer.is_empty() {
        return Ok(0);
    }
    let articles: HashMap<String, MarkedArticle> = db
        .marked_articles(source_id, 0)
        .map_err(text)?
        .into_iter()
        .map(|a| (a.key.clone(), a))
        .collect();
    let mut changed = 0;
    for (id, mut mark) in newer {
        let article = articles.get(&id.0);
        let here = article.is_some_and(|a| a.is(id.1));
        if joining && here && !mark.on {
            mark = MarkValue {
                on: true,
                clock: after(Some(&mark), 0),
                device: device.to_owned(),
            };
        }
        db.save_sync_mark(source_id, &id, &mark).map_err(text)?;
        if let Some(article) = article
            && here != mark.on
        {
            db.set_marked(article.id, id.1, mark.on).map_err(text)?;
            changed += 1;
        }
    }
    Ok(changed)
}

/// Première fusion : tout ce qui est déjà lu ou gardé ici part vers les autres.
fn add_all(db: &Database, source_id: i64, device: &str) -> Result<(), String> {
    let known = db.sync_marks_of(source_id).map_err(text)?;
    for article in db.marked_articles(source_id, 0).map_err(text)? {
        for kind in [MarkKind::Read, MarkKind::Kept] {
            let id = (article.key.clone(), kind);
            if article.is(kind) && !known.contains_key(&id) {
                let mark = MarkValue {
                    on: true,
                    clock: after(None, article.received_at.saturating_mul(1000)),
                    device: device.to_owned(),
                };
                db.save_sync_mark(source_id, &id, &mark).map_err(text)?;
            }
        }
    }
    Ok(())
}

/// Marques qu'apportent les articles gardés d'un fichier : elles peuvent arriver
/// avant celles du fichier principal.
pub fn of_kept(records: &[KeptRecord], device: &str) -> Vec<FeedMarks> {
    records
        .iter()
        .map(|r| FeedMarks {
            feed: r.article.feed_url.clone(),
            marks: vec![FileMark(r.key.clone(), 1, 1, r.clock, device.to_owned())],
        })
        .collect()
}

/// Ajoute ici les articles gardés ailleurs, une fois les marques fusionnées. Rend
/// le nombre d'articles ajoutés, et si tout a pu être traité : une source qui
/// n'est pas encore arrivée demande de relire le fichier.
pub fn add_kept(
    db: &mut Database,
    records: &[KeptRecord],
    now: i64,
) -> Result<(usize, bool), String> {
    let (mut added, mut complete) = (0, true);
    let mut marks: Marks = HashMap::new();
    let mut present: HashMap<i64, HashSet<String>> = HashMap::new();
    for record in records {
        let Ok(feed) = validate_feed_url(&record.article.feed_url) else {
            continue;
        };
        let Some(source_id) = source_of(db, feed.as_str())? else {
            complete &= db
                .has_sync_item(items::SOURCE, feed.as_str())
                .map_err(text)?;
            continue;
        };
        let kept = marks_of(db, &mut marks, source_id)?
            .get(&(record.key.clone(), MarkKind::Kept))
            .is_some_and(|m| m.on);
        if !kept {
            continue;
        }
        let here = match present.entry(source_id) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(new) => {
                let articles = db.marked_articles(source_id, 0).map_err(text)?;
                new.insert(articles.into_iter().map(|a| a.key).collect())
            }
        };
        // Déjà là, le plus souvent : rien à analyser.
        if !here.insert(record.key.clone()) {
            continue;
        }
        let article = saved_article(&record.article);
        let Some(key) = dedup_key(&article).filter(|k| mark_key(k) == record.key) else {
            here.remove(&record.key);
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
    }
    Ok((added, complete))
}

/// Toutes les marques, pour le fichier principal.
pub fn collect(db: &Database) -> Result<Vec<FeedMarks>, String> {
    let mut feeds: Vec<FeedMarks> = Vec::new();
    for (feed, id, mark) in db.sync_marks().map_err(text)? {
        let mark = FileMark::new(id, mark);
        match feeds.last_mut() {
            Some(last) if last.feed == feed => last.marks.push(mark),
            _ => feeds.push(FeedMarks {
                feed,
                marks: vec![mark],
            }),
        }
    }
    Ok(feeds)
}

/// Prépare le fichier des articles gardés par cet ordinateur ; `None` s'il est à jour.
pub fn prepare_kept(
    db: &Database,
    folder: &Path,
    device: &str,
    computer: &str,
) -> Result<Option<ToWrite>, String> {
    let mut marks: Marks = HashMap::new();
    let mut ours: Vec<(KeptArticle, i64)> = Vec::new();
    for article in db.kept_articles().map_err(text)? {
        let id = (article.key.clone(), MarkKind::Kept);
        if let Some(mark) = marks_of(db, &mut marks, article.source_id)?.get(&id)
            && mark.on
            && mark.device == device
        {
            ours.push((article, mark.clock));
        }
    }
    ours.truncate(MAX_KEPT_ARTICLES);
    let name = file::kept_name(device);
    let exists = folder.join(&name).is_file();
    // Sans lire les contenus : leur taille suffit à voir qu'ils ont changé.
    let signature: Vec<String> = ours
        .iter()
        .map(|(a, clock)| format!("{} {} {} {clock}", a.source_id, a.key, a.content_bytes))
        .collect();
    let signature = fnv1a(
        std::iter::once(computer)
            .chain(signature.iter().map(String::as_str))
            .map(str::as_bytes),
    );
    if (ours.is_empty() && !exists)
        || (exists && db.sync_get(SyncKey::KeptContent).map_err(text)?.as_ref() == Some(&signature))
    {
        return Ok(None);
    }
    let mut file = KeptFile {
        format: file::FORMAT.to_owned(),
        version: file::VERSION,
        device: device.to_owned(),
        name: computer.to_owned(),
        articles: Vec::new(),
    };
    let saved: HashMap<i64, _> = db
        .saved_articles()
        .map_err(text)?
        .into_iter()
        .filter(|a| a.is_kept)
        .map(|a| (a.id, a))
        .collect();
    let mut room = MAX_KEPT_FILE_BYTES - 1024;
    for (kept, clock) in ours {
        let Some(saved) = saved.get(&kept.id) else {
            continue;
        };
        let mut record = KeptRecord {
            key: kept.key,
            clock,
            article: BackupArticle::from(saved.clone()),
        };
        let content = db.article_content(kept.id).map_err(text)?;
        record.article.content = content.and_then(|(content, _)| content);
        let size = |r: &KeptRecord| serde_json::to_vec(r).map_or(usize::MAX, |v| v.len() + 1);
        if size(&record) > room {
            // Sans son contenu : l'autre ordinateur aura au moins l'article.
            record.article.content = None;
        }
        let Some(left) = room.checked_sub(size(&record)) else {
            break;
        };
        room = left;
        file.articles.push(record);
    }
    db.sync_set(SyncKey::KeptContent, &signature)
        .map_err(text)?;
    let bytes = serde_json::to_vec(&file).map_err(|e| e.to_string())?;
    Ok(Some(ToWrite { name, bytes }))
}
