//! L'état commun à tous les ordinateurs, en mémoire le temps d'un passage : ce
//! qui a changé ici, ce qui arrive des autres, et lequel gagne.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use super::file::{self, FileItem};
use super::items::{self, Id, LocalItem};
use super::{MAX_DELETIONS, text};
use crate::db::{Database, SyncItem};

pub fn as_map(json: &str) -> Map<String, Value> {
    items::parse(json).unwrap_or_default()
}

fn to_json(map: &Map<String, Value>) -> String {
    Value::Object(map.clone()).to_string()
}

/// L'état commun, en mémoire le temps d'un passage.
pub struct State {
    pub items: BTreeMap<Id, SyncItem>,
    /// À écrire en base.
    touched: BTreeSet<Id>,
    /// Supprimés ailleurs mais gardés à la première fusion : à redonner aux autres.
    pub kept: BTreeSet<Id>,
    device: String,
    clock: i64,
}

impl State {
    pub fn load(db: &Database, device: &str, now_ms: i64) -> Result<Self, String> {
        let items: BTreeMap<Id, SyncItem> = db
            .sync_items()
            .map_err(text)?
            .into_iter()
            .map(|i| ((i.kind.clone(), i.key.clone()), i))
            .collect();
        let seen = items.values().map(|i| i.clock).max().unwrap_or(0);
        Ok(Self {
            items,
            touched: BTreeSet::new(),
            kept: BTreeSet::new(),
            device: device.to_owned(),
            clock: now_ms.max(seen + 1).min(file::MAX_CLOCK),
        })
    }

    /// Les changements faits ici depuis le dernier passage.
    pub fn add_local_changes(&mut self, current: &BTreeMap<Id, LocalItem>) {
        for (id, now) in current {
            let known = self.items.get(id);
            if known
                .and_then(|k| k.local.as_deref())
                .is_some_and(|l| as_map(l) == now.value)
            {
                continue;
            }
            // Un champ ajouté par une version plus récente de Tayori est gardé.
            let mut value = known
                .filter(|k| !k.deleted)
                .map(|k| as_map(&k.value))
                .unwrap_or_default();
            value.extend(now.value.clone());
            let json = to_json(&now.value);
            self.put(id, to_json(&value), false, Some((json, now.row.clone())));
        }
        let gone: Vec<Id> = self
            .items
            .iter()
            .filter(|(id, item)| item.local.is_some() && !current.contains_key(*id))
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            let row = self.items[&id].local_id.clone();
            let named = [items::CATEGORY, items::SOURCE].contains(&id.0.as_str());
            let renamed_to = current
                .iter()
                .take_while(|_| named)
                .find(|((kind, _), l)| *kind == id.0 && Some(&l.row) == row.as_ref())
                .map(|((_, key), l)| match l.value.get("name") {
                    // La clé d'une catégorie a perdu ses majuscules.
                    Some(Value::String(name)) => name.clone(),
                    _ => key.clone(),
                });
            let value = to_json(&items::to_map(&items::Deleted { renamed_to }));
            self.put(&id, value, true, None);
        }
    }

    fn put(&mut self, id: &Id, value: String, deleted: bool, local: Option<(String, String)>) {
        let (local, local_id) = local.unzip();
        self.items.insert(
            id.clone(),
            SyncItem {
                kind: id.0.clone(),
                key: id.1.clone(),
                value,
                deleted,
                clock: self.clock,
                device: self.device.clone(),
                local,
                local_id,
            },
        );
        self.touched.insert(id.clone());
    }

    /// Prend les éléments plus récents que les nôtres ; rend ceux à écrire dans la base.
    pub fn merge(
        &mut self,
        received: Vec<FileItem>,
        mut keep_ours: impl FnMut(&Id) -> bool,
    ) -> Vec<Id> {
        let mut changed = Vec::new();
        for item in received {
            if !items::KINDS.contains(&item.kind.as_str()) {
                continue;
            }
            let value = to_json(&item.value);
            if value.len() > file::MAX_VALUE_BYTES {
                continue;
            }
            // Même laissé de côté : ce que nous écrirons ensuite sera plus récent.
            self.clock = self.clock.max(item.clock + 1).min(file::MAX_CLOCK);
            let id = (item.kind, item.key);
            let known = self.items.get(&id);
            if known.is_some_and(|k| (k.clock, &k.device) >= (item.clock, &item.device)) {
                continue;
            }
            if known.is_none() && self.items.len() >= file::MAX_ITEMS {
                continue;
            }
            if item.deleted && keep_ours(&id) {
                self.kept.insert(id);
                continue;
            }
            let (local, local_id) =
                known.map_or((None, None), |k| (k.local.clone(), k.local_id.clone()));
            self.items.insert(
                id.clone(),
                SyncItem {
                    kind: id.0.clone(),
                    key: id.1.clone(),
                    value,
                    deleted: item.deleted,
                    clock: item.clock,
                    device: item.device,
                    local,
                    local_id,
                },
            );
            self.touched.insert(id.clone());
            changed.push(id);
        }
        // Un même élément peut venir de plusieurs fichiers.
        changed.sort();
        changed.dedup();
        changed
    }

    /// Note ce que la base contient vraiment après l'écriture : une valeur refusée
    /// ou corrigée n'est pas prise pour un changement fait ici.
    pub fn note_local(&mut self, current: &BTreeMap<Id, LocalItem>) {
        for (id, item) in &mut self.items {
            let now = current.get(id);
            let local = now.map(|l| to_json(&l.value));
            let row = now.map(|l| l.row.clone());
            if item.local != local || item.local_id != row {
                item.local = local;
                item.local_id = row;
                self.touched.insert(id.clone());
            }
        }
    }

    pub fn save(&self, db: &Database) -> Result<(), String> {
        for id in &self.touched {
            db.save_sync_item(&self.items[id]).map_err(text)?;
        }
        db.trim_sync_deletions(MAX_DELETIONS).map_err(text)
    }

    /// Ajoute comme des changements faits ici ce que seul cet ordinateur avait.
    pub fn add_new(&mut self, ours: &BTreeMap<Id, LocalItem>) {
        for (id, item) in ours {
            let json = to_json(&item.value);
            self.put(id, json.clone(), false, Some((json, item.row.clone())));
        }
    }
}
