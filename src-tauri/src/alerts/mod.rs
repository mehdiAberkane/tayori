//! Mots-clés et notifications des nouveaux articles.
//!
//! `Watcher` note le dernier article connu avant un passage d'actualisation
//! automatique, puis prépare la notification des articles arrivés pendant ce
//! passage. L'envoi lui-même (plugin de notification) se fait dans `lib.rs`.

pub mod keywords;
pub mod notify;
pub mod rules;

use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, Ordering};

use crate::db::Database;
use crate::refresh::lock;
use keywords::Matcher;
use notify::{Notice, plan};

/// Nombre maximal de nouveaux articles examinés pour une notification.
pub const MAX_ITEMS_PER_PASS: u32 = 1000;

/// Suit les articles arrivés pendant un passage.
#[derive(Debug, Default)]
pub struct Watcher {
    last_seen: AtomicI64,
}

impl Watcher {
    /// À appeler au début d'un passage.
    pub fn start(&self, db: &Mutex<Database>) {
        let db = lock(db);
        // Arrivés par une actualisation demandée : l'utilisateur est devant.
        let _ = db.clear_rule_notices();
        if let Ok(id) = db.last_article_id() {
            self.last_seen.store(id, Ordering::SeqCst);
        }
    }

    /// À appeler à la fin d'un passage : la notification à montrer, s'il y a
    /// lieu. Les articles déjà lus entre-temps ne sont pas annoncés.
    pub fn finish(&self, db: &Mutex<Database>) -> Option<Notice> {
        let after = self.last_seen.load(Ordering::SeqCst);
        let (items, keywords, last) = {
            let db = lock(db);
            let found = (
                db.new_items_after(after, MAX_ITEMS_PER_PASS).ok()?,
                db.list_keywords().ok()?,
                db.last_article_id().ok()?,
            );
            let _ = db.clear_rule_notices();
            found
        };
        self.last_seen.store(last, Ordering::SeqCst);
        plan(&items, &Matcher::new(&keywords))
    }
}

#[cfg(test)]
mod tests;
