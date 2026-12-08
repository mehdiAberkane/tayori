//! Commandes appelées par la fenêtre. Chacune valide ses arguments : la fenêtre
//! n'est pas plus fiable qu'un flux.

use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;
use url::Url;

use crate::db::{Article, ArticleQuery, Database, NewSource, Source, UnreadCounts};
use crate::feeds::{self, FeedPreview, clean_text};
use crate::net::{AddressPolicy, Fetcher, check_url};
use crate::refresh::{self, RefreshReport, SourceReport};

/// Base partagée par les commandes ; une seule connexion, protégée par un verrou.
pub struct AppDb(pub Mutex<Database>);

/// Client réseau partagé.
pub struct AppNet(pub Fetcher);

/// Longueur maximale d'un nom de source.
pub const MAX_SOURCE_TITLE_CHARS: usize = 200;
/// Longueur maximale d'une adresse acceptée.
const MAX_URL_CHARS: usize = 2048;

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs().try_into().unwrap_or(i64::MAX))
}

fn lock(db: &AppDb) -> Result<MutexGuard<'_, Database>, String> {
    db.0.lock()
        .map_err(|_| "la base est indisponible : relancez l'application".to_owned())
}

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

#[tauri::command]
pub fn add_source(
    db: State<'_, AppDb>,
    feed_url: String,
    title: String,
    site_url: Option<String>,
) -> Result<Source, String> {
    let source = NewSource {
        feed_url: validate_feed_url(&feed_url)?.into(),
        site_url: validate_site_url(site_url.as_deref()),
        title: validate_title(&title)?,
        category_id: None,
    };
    let db = lock(&db)?;
    let id = db
        .insert_source(&source, now())
        .map_err(|e| e.to_string())?;
    db.get_source(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "source introuvable après l'ajout".to_owned())
}

#[tauri::command]
pub fn list_sources(db: State<'_, AppDb>) -> Result<Vec<Source>, String> {
    lock(&db)?.list_sources().map_err(|e| e.to_string())
}

#[tauri::command]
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

#[tauri::command]
pub fn delete_source(db: State<'_, AppDb>, id: i64) -> Result<bool, String> {
    lock(&db)?.delete_source(id).map_err(|e| e.to_string())
}

/// Taille maximale d'une page d'articles.
pub const MAX_PAGE_SIZE: u32 = 500;

/// Curseur de pagination : le dernier article de la page précédente.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cursor {
    pub sort_at: i64,
    pub id: i64,
}

/// Adresse qu'on accepte d'ouvrir dans le navigateur du système : http(s)
/// seulement, sans identifiants. Les adresses viennent des flux : non fiables.
pub fn validate_open_url(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw.trim()).map_err(|_| "adresse de l'article invalide".to_owned())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("seules les adresses http et https sont ouvertes".to_owned());
    }
    if !url.username().is_empty() || url.password().is_some() || url.host_str().is_none() {
        return Err("adresse de l'article refusée".to_owned());
    }
    Ok(url)
}

#[tauri::command]
pub fn list_articles(
    db: State<'_, AppDb>,
    source_id: Option<i64>,
    unread_only: bool,
    before: Option<Cursor>,
    limit: u32,
) -> Result<Vec<Article>, String> {
    let query = ArticleQuery {
        source_id,
        unread_only,
        before: before.map(|c| (c.sort_at, c.id)),
        limit: limit.clamp(1, MAX_PAGE_SIZE),
    };
    lock(&db)?
        .list_articles_page(&query)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn unread_counts(db: State<'_, AppDb>) -> Result<UnreadCounts, String> {
    lock(&db)?.unread_counts().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_article_read(db: State<'_, AppDb>, id: i64, read: bool) -> Result<bool, String> {
    lock(&db)?.set_read(id, read).map_err(|e| e.to_string())
}

/// Marque comme lus les articles d'une source, ou de toutes, déjà reçus.
#[tauri::command]
pub fn mark_all_read(db: State<'_, AppDb>, source_id: Option<i64>) -> Result<u64, String> {
    lock(&db)?
        .mark_all_read(source_id, now())
        .map_err(|e| e.to_string())
}

/// Ouvre un article dans le navigateur du système et le marque comme lu.
/// La fenêtre ne donne que l'identifiant : l'adresse est relue en base et
/// vérifiée ici, la fenêtre n'a aucun droit d'ouvrir une adresse elle-même.
#[tauri::command]
pub fn open_article(app: AppHandle, db: State<'_, AppDb>, id: i64) -> Result<(), String> {
    let url = {
        let db = lock(&db)?;
        let url = db
            .article_url(id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "cet article n'existe plus".to_owned())?
            .ok_or_else(|| "cet article n'a pas d'adresse".to_owned())?;
        let url = validate_open_url(&url)?;
        db.set_read(id, true).map_err(|e| e.to_string())?;
        url
    };
    app.opener()
        .open_url(url.as_str(), None::<&str>)
        .map_err(|_| "impossible d'ouvrir le navigateur".to_owned())
}

/// Actualise toutes les sources ; une source en erreur n'arrête pas les autres.
#[tauri::command]
pub async fn refresh_all_sources(
    db: State<'_, AppDb>,
    net: State<'_, AppNet>,
) -> Result<RefreshReport, String> {
    let fetcher = net.0.clone();
    refresh::refresh_all(&fetcher, &db.0, now()).await
}

/// Actualise une seule source.
#[tauri::command]
pub async fn refresh_source(
    db: State<'_, AppDb>,
    net: State<'_, AppNet>,
    id: i64,
) -> Result<SourceReport, String> {
    let fetcher = net.0.clone();
    Ok(refresh::refresh_source(&fetcher, &db.0, id, now()).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seules_les_adresses_http_s_sont_ouvertes() {
        assert!(validate_open_url("https://exemple.fr/article").is_ok());
        assert!(validate_open_url(" http://exemple.fr/a?b=c ").is_ok());
        for refusee in [
            "javascript:alert(1)",
            "file:///C:/Windows/System32/calc.exe",
            "data:text/html,<script>alert(1)</script>",
            "ftp://exemple.fr/x",
            "smb://serveur/partage",
            "https://moi:secret@exemple.fr/",
            "mailto:a@exemple.fr",
            "pas une adresse",
            "",
        ] {
            assert!(validate_open_url(refusee).is_err(), "{refusee}");
        }
    }

    #[test]
    fn un_nom_de_source_est_nettoye_et_borne() {
        assert_eq!(validate_title("  Mon   blog  ").unwrap(), "Mon blog");
        assert_eq!(validate_title("<b>Gras</b>").unwrap(), "Gras");
        assert_eq!(
            validate_title(&"é".repeat(500)).unwrap().chars().count(),
            MAX_SOURCE_TITLE_CHARS
        );
        assert!(validate_title("   ").is_err());
        assert!(validate_title("<script>x</script>").is_err());
    }

    #[test]
    fn une_adresse_de_flux_interne_ou_exotique_est_refusee() {
        assert_eq!(
            validate_feed_url(" https://exemple.fr/feed ")
                .unwrap()
                .as_str(),
            "https://exemple.fr/feed"
        );
        for refusee in [
            "exemple.fr/feed",
            "http://localhost/feed",
            "http://192.168.0.2/rss",
            "file:///etc/passwd",
            "javascript:alert(1)",
        ] {
            assert!(validate_feed_url(refusee).is_err(), "{refusee}");
        }
        let longue = format!("https://exemple.fr/{}", "a".repeat(MAX_URL_CHARS));
        assert!(validate_feed_url(&longue).is_err());
    }

    #[test]
    fn une_adresse_de_site_invalide_est_simplement_oubliee() {
        assert_eq!(
            validate_site_url(Some("https://exemple.fr/")).as_deref(),
            Some("https://exemple.fr/")
        );
        assert_eq!(validate_site_url(Some("javascript:alert(1)")), None);
        assert_eq!(validate_site_url(Some("http://10.0.0.1/")), None);
        assert_eq!(validate_site_url(None), None);
    }
}
