//! Articles lus et gardés (TAY-80), et suivi des avis (TAY-81) : des marques, qui
//! voyagent dans le fichier principal de chaque ordinateur.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use super::file::{MAX_CLOCK, is_device_id};
use super::text;
use crate::db::{Database, MarkId, MarkKind, MarkValue, MarkedArticle};
use crate::transfer::bounded;

/// Marques gardées en tout : environ 3 Mo dans le fichier.
pub const MAX_MARKS: usize = 40_000;
/// Une lecture est partagée pendant 200 jours : plus que la vie d'un non lu.
const KEEP_READ_MARKS_MS: i64 = 200 * 24 * 3600 * 1000;

/// `[empreinte, état, valeur, heure, ordinateur]` : court, car il y en a beaucoup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileMark(String, u8, u8, i64, String);

impl FileMark {
    fn new((key, kind): MarkId, mark: MarkValue) -> Self {
        Self(key, kind.code(), mark.value, mark.clock, mark.device)
    }

    fn checked(self) -> Option<(MarkId, MarkValue)> {
        let Self(key, kind, value, clock, device) = self;
        let kind = MarkKind::from_code(kind)?;
        let valid = is_device_id(&key)
            && value <= kind.max()
            && (1..=MAX_CLOCK).contains(&clock)
            && is_device_id(&device);
        let mark = MarkValue {
            value,
            clock,
            device,
        };
        valid.then_some(((key, kind), mark))
    }
}

/// Marque « gardé », telle que le second fichier la répète.
pub fn kept_mark(key: &str, clock: i64, device: &str) -> FileMark {
    FileMark(
        key.to_owned(),
        MarkKind::Kept.code(),
        1,
        clock,
        device.to_owned(),
    )
}

/// Marques d'une source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeedMarks {
    pub feed: String,
    #[serde(deserialize_with = "bounded::vec::<_, _, MAX_MARKS>")]
    pub marks: Vec<FileMark>,
}

/// Marques par source, chargées une seule fois.
pub type Marks = HashMap<i64, HashMap<MarkId, MarkValue>>;

pub fn marks_of<'a>(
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
        if before.is_some_and(|m| m.value == t.value) {
            continue;
        }
        let mark = MarkValue {
            value: t.value,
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
        let here = article.map_or(0, |a| a.value(id.1));
        if joining && here > 0 && mark.value == 0 {
            mark = MarkValue {
                value: here,
                clock: after(Some(&mark), 0),
                device: device.to_owned(),
            };
        }
        db.save_sync_mark(source_id, &id, &mark).map_err(text)?;
        if let Some(article) = article
            && here != mark.value
        {
            db.set_marked(article.id, id.1, mark.value).map_err(text)?;
            changed += 1;
        }
    }
    Ok(changed)
}

/// Première fusion : tout ce qui est déjà lu ou gardé ici part vers les autres.
fn add_all(db: &Database, source_id: i64, device: &str) -> Result<(), String> {
    let known = db.sync_marks_of(source_id).map_err(text)?;
    for article in db.marked_articles(source_id, 0).map_err(text)? {
        for kind in MarkKind::ALL {
            let id = (article.key.clone(), kind);
            let value = article.value(kind);
            if value > 0 && !known.contains_key(&id) {
                let mark = MarkValue {
                    value,
                    clock: after(None, article.received_at.saturating_mul(1000)),
                    device: device.to_owned(),
                };
                db.save_sync_mark(source_id, &id, &mark).map_err(text)?;
            }
        }
    }
    Ok(())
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
