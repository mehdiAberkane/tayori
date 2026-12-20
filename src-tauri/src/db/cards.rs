//! Affichage du fil en cartes, avec l'image de chaque article (TAY-73).

use rusqlite::OptionalExtension;

use super::{Database, DbResult};

const KEY_CARDS: &str = "feed_cards";

impl Database {
    /// Le fil s'affiche en cartes : les vignettes peuvent être chargées.
    pub fn feed_cards(&self) -> DbResult<bool> {
        Ok(self.setting(KEY_CARDS)?.as_deref() == Some("1"))
    }

    pub fn set_feed_cards(&self, cards: bool) -> DbResult<()> {
        self.set_setting(KEY_CARDS, if cards { "1" } else { "0" })
    }

    /// Adresse de l'image d'un article, s'il en a une.
    pub fn article_image_url(&self, article_id: i64) -> DbResult<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT image_url FROM articles WHERE id = ?1")?
            .query_row([article_id], |row| row.get(0))
            .optional()?
            .flatten())
    }
}
