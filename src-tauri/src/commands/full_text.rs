//! Article entier, à la demande ou dès l'ouverture selon la source.

use std::sync::Mutex;

use tauri::State;

use super::reader::{ArticleView, Stored, validate_open_url};
use super::{AppDb, AppNet, lock};
use crate::db::{Database, FullText, MAX_INDEXED_CHARS};
use crate::feeds::clean_text_max;
use crate::net::Fetch;
use crate::reader::full_text::{extract, fetch_page};
use crate::reader::images::ArticleImages;

/// Va chercher la page de l'article et range son texte à la place de l'extrait.
/// La fenêtre ne donne que l'identifiant : l'adresse est relue en base.
pub(super) async fn load<F: Fetch>(db: &Mutex<Database>, net: &F, id: i64) -> Result<(), String> {
    let (url, title, known) = {
        let db = db.lock().unwrap_or_else(|p| p.into_inner());
        match db.full_text(id).map_err(|e| e.to_string())? {
            FullText::Loaded => return Ok(()),
            FullText::Unavailable => {
                return Err("cet article ne peut pas être chargé en entier".to_owned());
            }
            FullText::Available | FullText::Automatic => {}
        }
        let gone = || "cet article n'existe plus".to_owned();
        let article = db
            .get_article(id)
            .map_err(|e| e.to_string())?
            .ok_or_else(gone)?;
        let (content, url) = db
            .article_content(id)
            .map_err(|e| e.to_string())?
            .ok_or_else(gone)?;
        (
            validate_open_url(url.as_deref().unwrap_or(""))?,
            article.title,
            content.unwrap_or_default(),
        )
    };
    let page = fetch_page(net, &url).await.map_err(|e| e.to_string())?;
    // Analyser une page occupe le processeur : pas sur le fil du réseau.
    let (content, index_text) = tokio::task::spawn_blocking(move || {
        extract(
            &page.body,
            page.content_type.as_deref(),
            &page.url,
            &title,
            &known,
        )
        .map(|html| {
            let text = clean_text_max(&html, MAX_INDEXED_CHARS);
            (html, text)
        })
    })
    .await
    .map_err(|_| "lecture de la page interrompue".to_owned())?
    .map_err(|e| e.to_string())?;
    let saved = db
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .save_full_text(id, &content, &index_text)
        .map_err(|e| e.to_string())?;
    if saved {
        Ok(())
    } else {
        Err("cet article n'existe plus".to_owned())
    }
}

/// Charge l'article entier et le rend prêt pour le lecteur.
#[tauri::command]
pub async fn load_full_article(
    db: State<'_, AppDb>,
    net: State<'_, AppNet>,
    images: State<'_, ArticleImages>,
    id: i64,
) -> Result<ArticleView, String> {
    load(&db.0, &net.0, id).await?;
    let stored = Stored::read(&*lock(&db)?, id)?;
    let (view, found) = stored.into_view();
    images.replace(id, found);
    Ok(view)
}

/// Charger en entier, dès l'ouverture, les articles d'une source (coupé par défaut).
#[tauri::command(async)]
pub fn set_source_load_full(db: State<'_, AppDb>, id: i64, load: bool) -> Result<bool, String> {
    lock(&db)?
        .set_source_load_full(id, load)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "full_text_tests.rs"]
mod tests;
