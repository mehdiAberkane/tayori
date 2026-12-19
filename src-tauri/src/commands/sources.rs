//! Sources : recherche de flux, ajout, nom, suppression.

use tauri::State;
use url::Url;

use super::{AppDb, AppNet, lock, now, read};
use crate::db::{Database, NewSource, Source};
use crate::feeds::{self, FeedPreview, clean_text};
use crate::kinds::page::{self, PagePreview};
use crate::kinds::vulns::Provider;
use crate::net::{AddressPolicy, check_url};

/// Longueur maximale d'un nom de source.
pub const MAX_SOURCE_TITLE_CHARS: usize = 200;
/// Longueur maximale d'une adresse acceptée.
pub(super) const MAX_URL_CHARS: usize = 2048;

/// Nom de source : texte brut, espaces regroupés, non vide, longueur bornée.
pub fn validate_title(title: &str) -> Result<String, String> {
    let clean: String = clean_text(title)
        .chars()
        .take(MAX_SOURCE_TITLE_CHARS)
        .collect();
    if clean.is_empty() {
        Err("le nom de la source ne peut pas être vide".to_owned())
    } else {
        Ok(clean)
    }
}

/// Adresse de flux : http(s), pas d'adresse interne, longueur bornée.
pub fn validate_feed_url(raw: &str) -> Result<Url, String> {
    let raw = raw.trim();
    if raw.chars().count() > MAX_URL_CHARS {
        return Err("adresse trop longue".to_owned());
    }
    let url = Url::parse(raw).map_err(|_| "adresse de flux invalide".to_owned())?;
    check_url(&url, AddressPolicy::default()).map_err(|e| e.to_string())?;
    Ok(url)
}

/// Adresse du site, facultative : gardée seulement si elle est valide.
pub fn validate_site_url(raw: Option<&str>) -> Option<String> {
    raw.and_then(|r| validate_feed_url(r).ok())
        .map(String::from)
}

#[tauri::command]
pub async fn discover_feeds(
    net: State<'_, AppNet>,
    url: String,
) -> Result<Vec<FeedPreview>, String> {
    if url.chars().count() > MAX_URL_CHARS {
        return Err("adresse trop longue".to_owned());
    }
    let fetcher = net.0.clone();
    feeds::discover(&fetcher, &url, AddressPolicy::default())
        .await
        .map_err(|e| e.to_string())
}

/// Aperçu d'une page à suivre : les liens trouvés avec le sélecteur.
#[tauri::command]
pub async fn preview_page(
    net: State<'_, AppNet>,
    url: String,
    selector: String,
) -> Result<PagePreview, String> {
    if url.chars().count() > MAX_URL_CHARS {
        return Err("adresse trop longue".to_owned());
    }
    let fetcher = net.0.clone();
    page::preview(&fetcher, &url, &selector, AddressPolicy::default())
        .await
        .map_err(|e| e.to_string())
}

/// Sélecteur d'une page suivie, vérifié ; `None` pour un flux.
pub fn validate_link_selector(selector: Option<&str>) -> Result<Option<String>, String> {
    selector
        .map(|s| page::validate_selector(s).map_err(|e| e.to_string()))
        .transpose()
}

/// Ajoute une source : un flux, ou une page suivie si `link_selector` est donné.
#[tauri::command(async)]
pub fn add_source(
    db: State<'_, AppDb>,
    feed_url: String,
    title: String,
    site_url: Option<String>,
    category_id: Option<i64>,
    link_selector: Option<String>,
) -> Result<Source, String> {
    let source = NewSource {
        feed_url: validate_feed_url(&feed_url)?.into(),
        site_url: validate_site_url(site_url.as_deref()),
        title: validate_title(&title)?,
        category_id,
        link_selector: validate_link_selector(link_selector.as_deref())?,
    };
    insert_source(&*lock(&db)?, &source)
}

fn insert_source(db: &Database, source: &NewSource) -> Result<Source, String> {
    let id = db.insert_source(source, now()).map_err(|e| e.to_string())?;
    db.get_source(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "source introuvable après l'ajout".to_owned())
}

/// Suit une base de vulnérabilités. La fenêtre ne donne qu'un choix et un
/// mot-clé : l'adresse est construite ici.
#[tauri::command(async)]
pub fn add_vuln_source(
    db: State<'_, AppDb>,
    provider: Provider,
    category_id: Option<i64>,
) -> Result<Source, String> {
    let (feed_url, title, site_url) = provider.source()?;
    let source = NewSource {
        feed_url,
        site_url: Some(site_url.to_owned()),
        title,
        category_id,
        link_selector: None,
    };
    insert_source(&*lock(&db)?, &source)
}

#[tauri::command(async)]
pub fn list_sources(db: State<'_, AppDb>) -> Result<Vec<Source>, String> {
    read(&db)?.list_sources().map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn rename_source(db: State<'_, AppDb>, id: i64, title: String) -> Result<Source, String> {
    let title = validate_title(&title)?;
    let db = lock(&db)?;
    if !db.rename_source(id, &title).map_err(|e| e.to_string())? {
        return Err("cette source n'existe plus".to_owned());
    }
    db.get_source(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "cette source n'existe plus".to_owned())
}

#[tauri::command(async)]
pub fn delete_source(db: State<'_, AppDb>, id: i64) -> Result<bool, String> {
    lock(&db)?.delete_source(id).map_err(|e| e.to_string())
}
