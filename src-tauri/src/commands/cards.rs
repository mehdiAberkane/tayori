//! Affichage du fil en cartes, et leurs vignettes (TAY-73).
//!
//! Choisir les cartes vaut accord pour charger les vignettes : le site qui
//! héberge chaque image voit l'adresse IP. La commande le revérifie, et charge
//! `MAX_PARALLEL` vignettes à la fois, de `MAX_THUMBNAIL_BYTES` au plus.

use tauri::State;
use tokio::sync::Semaphore;

use super::{AppDb, AppNet, lock, read};
use crate::reader::{image_target, load_thumbnail};

/// Vignettes chargées en même temps.
pub const MAX_PARALLEL: usize = 4;

/// Places pour les chargements de vignettes.
pub struct Thumbnails(Semaphore);

impl Default for Thumbnails {
    fn default() -> Self {
        Self(Semaphore::new(MAX_PARALLEL))
    }
}

#[tauri::command(async)]
pub fn feed_cards(db: State<'_, AppDb>) -> Result<bool, String> {
    read(&db)?.feed_cards().map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn set_feed_cards(db: State<'_, AppDb>, cards: bool) -> Result<(), String> {
    lock(&db)?.set_feed_cards(cards).map_err(|e| e.to_string())
}

/// La vignette d'un article, en binaire (type puis octets) ; seulement en cartes.
#[tauri::command]
pub async fn load_article_thumbnail(
    db: State<'_, AppDb>,
    net: State<'_, AppNet>,
    thumbnails: State<'_, Thumbnails>,
    id: i64,
) -> Result<tauri::ipc::Response, String> {
    let raw = {
        let db = read(&db)?;
        if !db.feed_cards().map_err(|e| e.to_string())? {
            return Err("affichage en cartes désactivé".to_owned());
        }
        db.article_image_url(id).map_err(|e| e.to_string())?
    };
    let url = raw
        .as_deref()
        .and_then(|raw| image_target(raw, None))
        .ok_or_else(|| "cet article n'a pas d'image".to_owned())?;
    let _slot = thumbnails.0.acquire().await.map_err(|e| e.to_string())?;
    load_thumbnail(&net.0, &url)
        .await
        .map(tauri::ipc::Response::new)
        .map_err(|e| e.to_string())
}
