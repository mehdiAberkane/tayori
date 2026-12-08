//! Commandes appelées par la fenêtre. Chacune valide ses arguments : la fenêtre
//! n'est pas plus fiable qu'un flux.

use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use tauri::State;
use url::Url;

use crate::db::{Database, NewSource, Source};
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
