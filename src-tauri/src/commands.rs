//! Commandes appelées par la fenêtre. Chacune valide ses arguments : la fenêtre
//! n'est pas plus fiable qu'un flux.

use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;
use url::Url;

use crate::alerts::keywords::{self, Keyword, KeywordMode, MAX_KEYWORDS, Matcher};
use crate::db::{AiProvider, Settings};
use crate::db::{
    Article, ArticleFilter, ArticleQuery, ArticleScope, Category, Database, NewSource, Source,
    UnreadCounts,
};
use crate::feeds::{self, FeedPreview, clean_text};
use crate::kinds::page::{self, PagePreview};
use crate::kinds::vulns::Provider;
use crate::net::{AddressPolicy, Fetcher, check_url};
use crate::products::{self, MAX_PRODUCTS, Watchlist, sbom};
use crate::reader::images::ArticleImages;
use crate::reader::{self, Node};
use crate::refresh::schedule::{MAX_INTERVAL_MINUTES, MIN_INTERVAL_MINUTES};
use crate::refresh::scheduler::Scheduler;
use crate::refresh::{self, RefreshReport, SourceReport};
use crate::transfer::{
    self, ImportPreview, ImportResult, MAX_BACKUP_BYTES, RestorePreview, RestoreResult,
    opml::MAX_OPML_BYTES,
};
use tauri_plugin_dialog::DialogExt;

/// Base partagée par les commandes ; une seule connexion, protégée par un verrou.
pub struct AppDb(pub Mutex<Database>);

/// Client réseau partagé.
pub struct AppNet(pub Fetcher);

/// Actualisation en arrière-plan.
pub struct AppScheduler(pub std::sync::Arc<Scheduler>);

/// Import en attente de confirmation : le fichier lu par Rust reste ici, la
/// fenêtre ne voit que l'aperçu et ne renvoie jamais le contenu.
#[derive(Default)]
pub struct AppPending(pub Mutex<Option<Pending>>);

pub enum Pending {
    Opml(Vec<transfer::opml::OpmlFeed>),
    Backup(Box<transfer::Backup>),
}

/// Durée de conservation maximale réglable pour les articles lus, en jours.
pub const MAX_KEEP_READ_DAYS: u32 = 3650;

/// Longueur maximale d'un nom de source.
pub const MAX_SOURCE_TITLE_CHARS: usize = 200;
/// Longueur maximale d'une adresse acceptée.
const MAX_URL_CHARS: usize = 2048;

pub(crate) fn now() -> i64 {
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
#[tauri::command]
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
#[tauri::command]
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

/// Périmètre du fil, tel qu'envoyé par la fenêtre.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Scope {
    All,
    Source {
        id: i64,
    },
    /// `id` absent : les sources sans catégorie.
    Category {
        id: Option<i64>,
    },
    /// Les articles gardés « à lire plus tard ».
    Kept,
}

impl From<Scope> for ArticleScope {
    fn from(scope: Scope) -> Self {
        match scope {
            Scope::All => ArticleScope::All,
            Scope::Source { id } => ArticleScope::Source(id),
            Scope::Category { id } => ArticleScope::Category(id),
            Scope::Kept => ArticleScope::Kept,
        }
    }
}

/// Longueur maximale d'un nom de catégorie.
pub const MAX_CATEGORY_NAME_CHARS: usize = 60;

/// Nom de catégorie : texte brut, non vide, longueur bornée.
pub fn validate_category_name(name: &str) -> Result<String, String> {
    let clean: String = clean_text(name)
        .chars()
        .take(MAX_CATEGORY_NAME_CHARS)
        .collect();
    if clean.is_empty() {
        Err("le nom de la catégorie ne peut pas être vide".to_owned())
    } else {
        Ok(clean)
    }
}

/// Couleur : `#rrggbb` seulement (elle finit dans un style de la fenêtre).
pub fn validate_color(color: Option<&str>) -> Result<Option<String>, String> {
    match color {
        None => Ok(None),
        Some(c) => {
            let c = c.trim();
            let valid = c.len() == 7
                && c.starts_with('#')
                && c[1..].chars().all(|ch| ch.is_ascii_hexdigit());
            if valid {
                Ok(Some(c.to_ascii_lowercase()))
            } else {
                Err("couleur invalide (attendu : #rrggbb)".to_owned())
            }
        }
    }
}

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
#[expect(
    clippy::too_many_arguments,
    reason = "un argument par filtre envoyé par la fenêtre"
)]
pub fn list_articles(
    db: State<'_, AppDb>,
    scope: Scope,
    unread_only: bool,
    before: Option<Cursor>,
    limit: u32,
    search: Option<String>,
    since: Option<i64>,
    exploited_only: bool,
    products_only: bool,
) -> Result<Vec<Article>, String> {
    let query = ArticleQuery {
        scope: scope.into(),
        unread_only,
        search: validate_search(search)?,
        since,
        exploited_only,
        products_only,
        before: before.map(|c| (c.sort_at, c.id)),
        limit: limit.clamp(1, MAX_PAGE_SIZE),
    };
    let db = lock(&db)?;
    let mut articles = db.list_articles_page(&query).map_err(|e| e.to_string())?;
    let matcher = Matcher::new(&db.list_keywords().map_err(|e| e.to_string())?);
    if !matcher.is_empty() {
        for article in &mut articles {
            let marks = matcher.marks(&article.title, article.summary.as_deref());
            article.watched = marks.watched;
            article.muted_by = marks.muted_by;
        }
    }
    Ok(articles)
}

/// Longueur maximale d'une recherche.
pub const MAX_SEARCH_CHARS: usize = 200;

/// Recherche saisie : vide → aucune ; longueur bornée.
pub fn validate_search(search: Option<String>) -> Result<Option<String>, String> {
    match search {
        Some(s) if s.chars().count() > MAX_SEARCH_CHARS => Err("recherche trop longue".to_owned()),
        Some(s) if s.trim().is_empty() => Ok(None),
        other => Ok(other),
    }
}

/// Garde un article « à lire plus tard », ou le retire.
#[tauri::command]
pub fn set_article_kept(db: State<'_, AppDb>, id: i64, kept: bool) -> Result<bool, String> {
    lock(&db)?.set_kept(id, kept).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn unread_counts(db: State<'_, AppDb>) -> Result<UnreadCounts, String> {
    lock(&db)?.unread_counts().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_article_read(
    app: AppHandle,
    db: State<'_, AppDb>,
    id: i64,
    read: bool,
) -> Result<bool, String> {
    let changed = lock(&db)?.set_read(id, read).map_err(|e| e.to_string())?;
    crate::tray::update_unread(&app);
    Ok(changed)
}

/// Marque comme lus les articles d'une source, ou de toutes, déjà reçus.
#[tauri::command]
pub fn mark_all_read(
    app: AppHandle,
    db: State<'_, AppDb>,
    scope: Scope,
    search: Option<String>,
    since: Option<i64>,
    exploited_only: bool,
    products_only: bool,
) -> Result<u64, String> {
    // Les mêmes articles que ceux affichés : périmètre, recherche et période.
    let search = validate_search(search)?;
    let filter = ArticleFilter {
        scope: scope.into(),
        search: search.as_deref(),
        since,
        exploited_only,
        products_only,
    };
    let n = lock(&db)?
        .mark_all_read(&filter, now())
        .map_err(|e| e.to_string())?;
    crate::tray::update_unread(&app);
    Ok(n)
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

#[tauri::command]
pub fn list_categories(db: State<'_, AppDb>) -> Result<Vec<Category>, String> {
    lock(&db)?.list_categories().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn create_category(
    db: State<'_, AppDb>,
    name: String,
    color: Option<String>,
) -> Result<Category, String> {
    let name = validate_category_name(&name)?;
    let color = validate_color(color.as_deref())?;
    let db = lock(&db)?;
    let id = db
        .insert_category(&name, color.as_deref())
        .map_err(|e| e.to_string())?;
    db.get_category(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "catégorie introuvable après l'ajout".to_owned())
}

#[tauri::command]
pub fn rename_category(db: State<'_, AppDb>, id: i64, name: String) -> Result<bool, String> {
    let name = validate_category_name(&name)?;
    lock(&db)?
        .rename_category(id, &name)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_category_color(
    db: State<'_, AppDb>,
    id: i64,
    color: Option<String>,
) -> Result<bool, String> {
    let color = validate_color(color.as_deref())?;
    lock(&db)?
        .set_category_color(id, color.as_deref())
        .map_err(|e| e.to_string())
}

/// Supprime une catégorie ; ses sources passent « Sans catégorie ».
#[tauri::command]
pub fn delete_category(db: State<'_, AppDb>, id: i64) -> Result<bool, String> {
    lock(&db)?.delete_category(id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_source_category(
    db: State<'_, AppDb>,
    source_id: i64,
    category_id: Option<i64>,
) -> Result<bool, String> {
    lock(&db)?
        .set_source_category(source_id, category_id)
        .map_err(|_| "cette catégorie n'existe plus".to_owned())
}

/// Article prêt pour le lecteur : contenu nettoyé en arbre de nœuds.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArticleView {
    pub article: Article,
    pub content: Vec<Node>,
    pub load_images: bool,
    /// Modèle prêt à résumer l'article, s'il y en a un.
    pub summarizer: Option<AiProvider>,
}

fn base_url(url: Option<&str>) -> Option<Url> {
    url.and_then(|u| Url::parse(u).ok())
}

/// Contenu nettoyé d'un article enregistré.
fn sanitized(db: &Database, id: i64) -> Result<reader::Sanitized, String> {
    let (content, url) = db
        .article_content(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "cet article n'existe plus".to_owned())?;
    let base = base_url(url.as_deref());
    Ok(reader::sanitize(
        content.as_deref().unwrap_or(""),
        base.as_ref(),
    ))
}

/// Ouvre un article dans le lecteur et le marque comme lu.
#[tauri::command]
pub fn read_article(
    db: State<'_, AppDb>,
    images: State<'_, ArticleImages>,
    id: i64,
) -> Result<ArticleView, String> {
    let db = lock(&db)?;
    let sanitized = sanitized(&db, id)?;
    db.set_read(id, true).map_err(|e| e.to_string())?;
    let article = db
        .get_article(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "cet article n'existe plus".to_owned())?;
    let load_images = db.settings().map_err(|e| e.to_string())?.load_images;
    let summarizer = db.ai_settings().map_err(|e| e.to_string())?.ready();
    images.open(id, sanitized.images);
    Ok(ArticleView {
        article,
        content: sanitized.nodes,
        load_images,
        summarizer,
    })
}

/// Charge la n-ième image de l'article ouvert (la fenêtre ne donne qu'un
/// numéro) et la rend en adresse `data:`. Sans le réglage général, il faut que
/// l'utilisateur l'ait demandé pour cet article (`requested`).
#[tauri::command]
pub async fn load_article_image(
    db: State<'_, AppDb>,
    net: State<'_, AppNet>,
    images: State<'_, ArticleImages>,
    article_id: i64,
    index: usize,
    requested: bool,
) -> Result<String, String> {
    if !requested
        && !lock(&db)?
            .settings()
            .map_err(|e| e.to_string())?
            .load_images
    {
        return Err("chargement des images désactivé".to_owned());
    }
    images
        .load(&net.0, article_id, index)
        .await
        .map_err(|e| e.to_string())
}

/// Ouvre le n-ième lien d'un article dans le navigateur du système.
#[tauri::command]
pub fn open_article_link(
    app: AppHandle,
    db: State<'_, AppDb>,
    article_id: i64,
    index: usize,
) -> Result<(), String> {
    let url = {
        let db = lock(&db)?;
        sanitized(&db, article_id)?
            .links
            .get(index)
            .cloned()
            .ok_or_else(|| "lien introuvable".to_owned())?
    };
    let url = validate_open_url(url.as_str())?;
    app.opener()
        .open_url(url.as_str(), None::<&str>)
        .map_err(|_| "impossible d'ouvrir le navigateur".to_owned())
}

fn pending_slot<'a>(p: &'a State<'_, AppPending>) -> std::sync::MutexGuard<'a, Option<Pending>> {
    p.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Fenêtre « Ouvrir » du système, ouverte par Rust ; `None` si annulée.
async fn pick_file(
    app: &AppHandle,
    label: &str,
    extensions: &[&str],
) -> Option<std::path::PathBuf> {
    let dialog = app.dialog().file().add_filter(label, extensions);
    tauri::async_runtime::spawn_blocking(move || dialog.blocking_pick_file())
        .await
        .ok()
        .flatten()
        .and_then(|p| p.into_path().ok())
}

/// Fenêtre « Enregistrer » du système, ouverte par Rust ; `None` si annulée.
async fn save_file(
    app: &AppHandle,
    name: &str,
    label: &str,
    extensions: &[&str],
) -> Option<std::path::PathBuf> {
    let dialog = app
        .dialog()
        .file()
        .set_file_name(name)
        .add_filter(label, extensions);
    tauri::async_runtime::spawn_blocking(move || dialog.blocking_save_file())
        .await
        .ok()
        .flatten()
        .and_then(|p| p.into_path().ok())
}

fn write_file(path: &std::path::Path, content: &str) -> Result<(), String> {
    std::fs::write(path, content).map_err(|e| format!("écriture impossible : {e}"))
}

/// Choisit un fichier OPML et en montre l'aperçu ; rien n'est importé.
#[tauri::command]
pub async fn pick_opml(
    app: AppHandle,
    db: State<'_, AppDb>,
    pending: State<'_, AppPending>,
) -> Result<Option<ImportPreview>, String> {
    let Some(path) = pick_file(&app, "OPML", &["opml", "xml"]).await else {
        return Ok(None);
    };
    let bytes = transfer::read_capped(&path, MAX_OPML_BYTES)?;
    let feeds = transfer::opml::parse_opml(&bytes).map_err(|e| e.to_string())?;
    let preview = {
        let db = lock(&db)?;
        transfer::preview_import(&db, &feeds)?
    };
    *pending_slot(&pending) = Some(Pending::Opml(feeds));
    Ok(Some(preview))
}

/// Importe l'OPML dont l'aperçu a été montré.
#[tauri::command]
pub fn confirm_opml_import(
    db: State<'_, AppDb>,
    pending: State<'_, AppPending>,
    scheduler: State<'_, AppScheduler>,
) -> Result<ImportResult, String> {
    let Some(Pending::Opml(feeds)) = pending_slot(&pending).take() else {
        return Err("aucun import en attente".to_owned());
    };
    let result = {
        let db = lock(&db)?;
        transfer::apply_import(&db, &feeds, now())?
    };
    // Les nouvelles sources sont lues tout de suite.
    scheduler.0.wake();
    Ok(result)
}

/// Abandonne l'import ou la restauration en attente.
#[tauri::command]
pub fn cancel_pending(pending: State<'_, AppPending>) {
    *pending_slot(&pending) = None;
}

// --- Produits surveillés --------------------------------------------------------

#[tauri::command]
pub fn get_watchlist(db: State<'_, AppDb>) -> Result<Watchlist, String> {
    lock(&db)?.watchlist().map_err(|e| e.to_string())
}

/// Surveille un nom de produit.
#[tauri::command]
pub fn add_product(db: State<'_, AppDb>, name: String) -> Result<Watchlist, String> {
    let label = products::validate_product(&name)?;
    let db = lock(&db)?;
    let list = db.watchlist().map_err(|e| e.to_string())?;
    if list.products.len() >= MAX_PRODUCTS {
        return Err(format!("{MAX_PRODUCTS} produits au plus"));
    }
    if !db.add_product(&label).map_err(|e| e.to_string())? {
        return Err("ce produit est déjà surveillé".to_owned());
    }
    db.watchlist().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_product(db: State<'_, AppDb>, id: i64) -> Result<Watchlist, String> {
    let db = lock(&db)?;
    db.delete_product(id).map_err(|e| e.to_string())?;
    db.watchlist().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_project(db: State<'_, AppDb>, id: i64) -> Result<Watchlist, String> {
    let db = lock(&db)?;
    db.delete_project(id).map_err(|e| e.to_string())?;
    db.watchlist().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_products_notify(db: State<'_, AppDb>, notify: bool) -> Result<(), String> {
    lock(&db)?
        .set_products_notify(notify)
        .map_err(|e| e.to_string())
}

/// Lit un SBOM choisi par l'utilisateur et surveille ses dépendances : un nouveau
/// projet, ou celles de `project_id` remplacées. `None` si annulé.
#[tauri::command]
pub async fn import_sbom(
    app: AppHandle,
    db: State<'_, AppDb>,
    project_id: Option<i64>,
) -> Result<Option<products::ImportReport>, String> {
    let Some(path) = pick_file(&app, "SBOM CycloneDX", &["json"]).await else {
        return Ok(None);
    };
    let (sbom, file_name) = tauri::async_runtime::spawn_blocking(move || {
        let bytes = transfer::read_capped(&path, sbom::MAX_SBOM_BYTES)?;
        Ok::<_, String>((sbom::parse(&bytes)?, sbom::name_from_file(&path)))
    })
    .await
    .map_err(|e| e.to_string())??;
    products::save_sbom(&mut *lock(&db)?, &sbom, file_name, project_id, now()).map(Some)
}

/// Exporte les sources en OPML dans un fichier choisi ; `false` si annulé.
#[tauri::command]
pub async fn export_opml(app: AppHandle, db: State<'_, AppDb>) -> Result<bool, String> {
    let content = {
        let db = lock(&db)?;
        transfer::export_opml(&db)?
    };
    let Some(path) = save_file(&app, "tayori.opml", "OPML", &["opml"]).await else {
        return Ok(false);
    };
    write_file(&path, &content)?;
    Ok(true)
}

/// Sauvegarde complète dans un fichier choisi ; `false` si annulé.
#[tauri::command]
pub async fn export_backup(app: AppHandle, db: State<'_, AppDb>) -> Result<bool, String> {
    let backup = {
        let db = lock(&db)?;
        transfer::build_backup(&db, now())?
    };
    let content = serde_json::to_string_pretty(&backup).map_err(|e| e.to_string())?;
    let Some(path) = save_file(
        &app,
        "tayori-sauvegarde.json",
        "Sauvegarde Tayori",
        &["json"],
    )
    .await
    else {
        return Ok(false);
    };
    write_file(&path, &content)?;
    Ok(true)
}

/// Choisit une sauvegarde et en montre l'aperçu ; rien n'est restauré.
#[tauri::command]
pub async fn pick_backup(
    app: AppHandle,
    db: State<'_, AppDb>,
    pending: State<'_, AppPending>,
) -> Result<Option<RestorePreview>, String> {
    let Some(path) = pick_file(&app, "Sauvegarde Tayori", &["json"]).await else {
        return Ok(None);
    };
    let bytes = transfer::read_capped(&path, MAX_BACKUP_BYTES)?;
    let backup = transfer::parse_backup(&bytes)?;
    let preview = {
        let db = lock(&db)?;
        transfer::preview_restore(&db, &backup)?
    };
    *pending_slot(&pending) = Some(Pending::Backup(Box::new(backup)));
    Ok(Some(preview))
}

/// Restaure la sauvegarde dont l'aperçu a été montré (fusion, rien n'est supprimé).
#[tauri::command]
pub fn confirm_restore(
    db: State<'_, AppDb>,
    net: State<'_, AppNet>,
    pending: State<'_, AppPending>,
    scheduler: State<'_, AppScheduler>,
) -> Result<RestoreResult, String> {
    let Some(Pending::Backup(backup)) = pending_slot(&pending).take() else {
        return Err("aucune restauration en attente".to_owned());
    };
    let result = {
        let mut db = lock(&db)?;
        let result = transfer::apply_restore(&mut db, &backup, now())?;
        let settings = db.settings().map_err(|e| e.to_string())?;
        net.0.set_generic_user_agent(settings.generic_user_agent);
        result
    };
    scheduler.0.wake();
    Ok(result)
}

/// Actualise toutes les sources ; une source en erreur n'arrête pas les autres.
#[tauri::command]
pub async fn refresh_all_sources(
    app: AppHandle,
    db: State<'_, AppDb>,
    net: State<'_, AppNet>,
    scheduler: State<'_, AppScheduler>,
) -> Result<RefreshReport, String> {
    let fetcher = net.0.clone();
    let _pass = scheduler.0.lock_pass().await;
    let report = refresh::refresh_all(&fetcher, &db.0, now()).await;
    crate::tray::update_unread(&app);
    report
}

/// Actualise une seule source.
#[tauri::command]
pub async fn refresh_source(
    app: AppHandle,
    db: State<'_, AppDb>,
    net: State<'_, AppNet>,
    scheduler: State<'_, AppScheduler>,
    id: i64,
) -> Result<SourceReport, String> {
    let fetcher = net.0.clone();
    let _pass = scheduler.0.lock_pass().await;
    refresh::refresh_exploited(&fetcher, &db.0, now()).await;
    let report = refresh::refresh_source(&fetcher, &db.0, id, now()).await;
    crate::tray::update_unread(&app);
    Ok(report)
}

/// Intervalle en minutes, dans les bornes acceptées.
pub fn validate_interval(minutes: u32) -> Result<u32, String> {
    if (MIN_INTERVAL_MINUTES..=MAX_INTERVAL_MINUTES).contains(&minutes) {
        Ok(minutes)
    } else {
        Err(format!(
            "intervalle hors limites ({MIN_INTERVAL_MINUTES} minutes à {} jours)",
            MAX_INTERVAL_MINUTES / 1440
        ))
    }
}

pub fn validate_keep_read_days(days: u32) -> Result<u32, String> {
    if days <= MAX_KEEP_READ_DAYS {
        Ok(days)
    } else {
        Err(format!(
            "durée de conservation hors limites (0 à {MAX_KEEP_READ_DAYS} jours)"
        ))
    }
}

#[tauri::command]
pub fn get_settings(db: State<'_, AppDb>) -> Result<Settings, String> {
    lock(&db)?.settings().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn update_settings(
    db: State<'_, AppDb>,
    net: State<'_, AppNet>,
    scheduler: State<'_, AppScheduler>,
    refresh_interval_minutes: u32,
    keep_read_days: u32,
    load_images: bool,
    generic_user_agent: bool,
) -> Result<Settings, String> {
    let settings = Settings {
        refresh_interval_minutes: validate_interval(refresh_interval_minutes)?,
        keep_read_days: validate_keep_read_days(keep_read_days)?,
        load_images,
        generic_user_agent,
    };
    lock(&db)?
        .save_settings(&settings)
        .map_err(|e| e.to_string())?;
    // Le nouvel intervalle et le nettoyage s'appliquent tout de suite.
    net.0.set_generic_user_agent(settings.generic_user_agent);
    scheduler.0.purge_soon();
    scheduler.0.wake();
    Ok(settings)
}

/// Taille de la base sur le disque, en octets.
#[tauri::command]
pub fn get_database_size(db: State<'_, AppDb>) -> Result<u64, String> {
    lock(&db)?.size_bytes().map_err(|e| e.to_string())
}

/// Intervalle propre à une source, ou `None` pour suivre les réglages.
#[tauri::command]
pub fn set_source_interval(
    db: State<'_, AppDb>,
    scheduler: State<'_, AppScheduler>,
    source_id: i64,
    minutes: Option<u32>,
) -> Result<bool, String> {
    let minutes = minutes.map(validate_interval).transpose()?;
    let changed = lock(&db)?
        .set_source_interval(source_id, minutes)
        .map_err(|e| e.to_string())?;
    scheduler.0.wake();
    Ok(changed)
}

// --- Mots-clés, notifications, lancement au démarrage ---------------------------

#[tauri::command]
pub fn list_keywords(db: State<'_, AppDb>) -> Result<Vec<Keyword>, String> {
    lock(&db)?.list_keywords().map_err(|e| e.to_string())
}

/// Ajoute un mot-clé suivi (`watch`) ou masqué (`mute`).
#[tauri::command]
pub fn add_keyword(
    db: State<'_, AppDb>,
    word: String,
    mode: KeywordMode,
    whole_word: bool,
    notify: bool,
) -> Result<Vec<Keyword>, String> {
    let word = keywords::validate_word(&word)?;
    let db = lock(&db)?;
    if db.count_keywords().map_err(|e| e.to_string())? >= MAX_KEYWORDS {
        return Err(format!("{MAX_KEYWORDS} mots-clés au plus"));
    }
    db.insert_keyword(&word, mode, whole_word, notify)
        .map_err(|e| e.to_string())?;
    db.list_keywords().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_keyword(db: State<'_, AppDb>, id: i64) -> Result<Vec<Keyword>, String> {
    let db = lock(&db)?;
    db.delete_keyword(id).map_err(|e| e.to_string())?;
    db.list_keywords().map_err(|e| e.to_string())
}

/// Notifications des nouveaux articles d'une source (coupées par défaut).
#[tauri::command]
pub fn set_source_notify(db: State<'_, AppDb>, id: i64, notify: bool) -> Result<bool, String> {
    lock(&db)?
        .set_source_notify(id, notify)
        .map_err(|e| e.to_string())
}

/// Notifications des nouveaux articles des sources d'une catégorie.
#[tauri::command]
pub fn set_category_notify(db: State<'_, AppDb>, id: i64, notify: bool) -> Result<bool, String> {
    lock(&db)?
        .set_category_notify(id, notify)
        .map_err(|e| e.to_string())
}

/// Tayori est-il lancé au démarrage de la session ?
#[tauri::command]
pub fn get_autostart(app: AppHandle) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

/// Lance (ou non) Tayori au démarrage de la session.
#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;
    let launcher = app.autolaunch();
    if enabled {
        launcher.enable()
    } else {
        launcher.disable()
    }
    .map_err(|e| e.to_string())?;
    launcher.is_enabled().map_err(|e| e.to_string())
}

/// La fenêtre signale si le PC est en ligne ; rien ne part hors ligne.
#[tauri::command]
pub fn set_online(scheduler: State<'_, AppScheduler>, online: bool) {
    scheduler.0.set_online(online);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_contenu_enregistre_est_nettoye_et_ses_liens_relus_par_numero() {
        use crate::db::{NewArticle, NewSource};
        let mut db = Database::open_in_memory().unwrap();
        let source = db
            .insert_source(
                &NewSource {
                    feed_url: "https://exemple.fr/feed".into(),
                    site_url: None,
                    title: "Exemple".into(),
                    category_id: None,
                    link_selector: None,
                },
                0,
            )
            .unwrap();
        db.insert_articles(
            source,
            &[NewArticle {
                guid: Some("1".into()),
                url: Some("https://exemple.fr/billets/1".into()),
                title: "Piège".into(),
                content: Some(
                    r#"<p onclick="x()">a <a href="../doc">doc</a> <a href="javascript:x()">non</a></p>
                       <img src="img.png" onerror="x()"><script>x()</script>"#
                        .into(),
                ),
                ..NewArticle::default()
            }],
            0,
        )
        .unwrap();
        let id = db.list_articles(None, 1).unwrap()[0].id;

        let s = sanitized(&db, id).unwrap();
        assert_eq!(s.links.len(), 1);
        assert_eq!(s.links[0].as_str(), "https://exemple.fr/doc");
        assert_eq!(s.images[0].as_str(), "https://exemple.fr/billets/img.png");
        let json = serde_json::to_string(&s.nodes).unwrap();
        assert!(
            !json.contains("onclick") && !json.contains("javascript") && !json.contains("script")
        );
        assert!(sanitized(&db, 9999).is_err());
    }

    #[test]
    fn les_reglages_hors_limites_sont_refuses() {
        assert_eq!(validate_interval(30), Ok(30));
        assert_eq!(
            validate_interval(MIN_INTERVAL_MINUTES),
            Ok(MIN_INTERVAL_MINUTES)
        );
        assert!(validate_interval(MIN_INTERVAL_MINUTES - 1).is_err());
        assert!(validate_interval(MAX_INTERVAL_MINUTES + 1).is_err());
        assert_eq!(validate_keep_read_days(0), Ok(0));
        assert!(validate_keep_read_days(MAX_KEEP_READ_DAYS + 1).is_err());
    }

    #[test]
    fn un_nom_de_categorie_est_nettoye_et_borne() {
        assert_eq!(validate_category_name("  IA  ").unwrap(), "IA");
        assert_eq!(validate_category_name("<i>Anime</i>").unwrap(), "Anime");
        assert_eq!(
            validate_category_name(&"x".repeat(200))
                .unwrap()
                .chars()
                .count(),
            MAX_CATEGORY_NAME_CHARS
        );
        assert!(validate_category_name("  ").is_err());
    }

    #[test]
    fn seule_une_couleur_rrggbb_est_acceptee() {
        assert_eq!(validate_color(None).unwrap(), None);
        assert_eq!(
            validate_color(Some("#3A86FF")).unwrap().as_deref(),
            Some("#3a86ff")
        );
        for refusee in [
            "red",
            "#fff",
            "#12345g",
            "url(javascript:alert(1))",
            "#123456; background:url(x)",
            "",
        ] {
            assert!(validate_color(Some(refusee)).is_err(), "{refusee}");
        }
    }

    #[test]
    fn le_perimetre_envoye_par_la_fenetre_est_lu() {
        let lu = |json: &str| ArticleScope::from(serde_json::from_str::<Scope>(json).unwrap());
        assert_eq!(lu(r#"{"kind":"all"}"#), ArticleScope::All);
        assert_eq!(lu(r#"{"kind":"source","id":3}"#), ArticleScope::Source(3));
        assert_eq!(
            lu(r#"{"kind":"category","id":2}"#),
            ArticleScope::Category(Some(2))
        );
        assert_eq!(
            lu(r#"{"kind":"category","id":null}"#),
            ArticleScope::Category(None)
        );
        assert_eq!(lu(r#"{"kind":"kept"}"#), ArticleScope::Kept);
        assert!(serde_json::from_str::<Scope>(r#"{"kind":"autre"}"#).is_err());
    }

    #[test]
    fn une_recherche_vide_ou_trop_longue_est_traitee() {
        assert_eq!(validate_search(None), Ok(None));
        assert_eq!(validate_search(Some("   ".into())), Ok(None));
        assert_eq!(
            validate_search(Some("rust".into())),
            Ok(Some("rust".into()))
        );
        assert!(validate_search(Some("x".repeat(MAX_SEARCH_CHARS + 1))).is_err());
    }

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

    #[test]
    fn le_selecteur_d_une_page_suivie_est_verifie() {
        assert_eq!(validate_link_selector(None), Ok(None));
        assert_eq!(
            validate_link_selector(Some("  h2 a ")),
            Ok(Some("h2 a".to_owned()))
        );
        assert!(validate_link_selector(Some("")).is_err());
        assert!(validate_link_selector(Some("h2 >> a")).is_err());
    }
}
