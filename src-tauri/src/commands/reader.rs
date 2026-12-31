//! Lecteur : contenu nettoyé, images, liens ouverts dans le navigateur.

use serde::Serialize;
use tauri::{AppHandle, Runtime, State};
use tauri_plugin_opener::OpenerExt;
use url::Url;

use super::{AppDb, AppNet, lock, now};
use crate::db::{AiProvider, Article, Database, FullText};
use crate::reader::images::ArticleImages;
use crate::reader::{self, Node};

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

/// Ouvre un article dans le navigateur du système et le marque comme lu.
/// La fenêtre ne donne que l'identifiant : l'adresse est relue en base et
/// vérifiée ici, la fenêtre n'a aucun droit d'ouvrir une adresse elle-même.
#[tauri::command(async)]
pub fn open_article<R: Runtime>(
    app: AppHandle<R>,
    db: State<'_, AppDb>,
    id: i64,
) -> Result<(), String> {
    let url = {
        let db = lock(&db)?;
        let url = db
            .article_url(id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "cet article n'existe plus".to_owned())?
            .ok_or_else(|| "cet article n'a pas d'adresse".to_owned())?;
        let url = validate_open_url(&url)?;
        db.set_read(id, true, now()).map_err(|e| e.to_string())?;
        url
    };
    app.opener()
        .open_url(url.as_str(), None::<&str>)
        .map_err(|_| "impossible d'ouvrir le navigateur".to_owned())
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
    pub full_text: FullText,
    /// Vidéo YouTube : elle se regarde dans le navigateur (TAY-77).
    pub video: bool,
    /// CVE citées par l'article, pour ouvrir leur fiche (TAY-67).
    pub cves: Vec<String>,
    /// Passages surlignés et notes (TAY-69).
    pub highlights: Vec<crate::db::Highlight>,
}

fn base_url(url: Option<&str>) -> Option<Url> {
    url.and_then(|u| Url::parse(u).ok())
}

/// Contenu brut d'un article et son adresse, tels qu'en base.
pub(super) struct RawContent {
    content: Option<String>,
    url: Option<String>,
}

impl RawContent {
    pub(super) fn read(db: &Database, id: i64) -> Result<Self, String> {
        let (content, url) = db
            .article_content(id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "cet article n'existe plus".to_owned())?;
        Ok(Self { content, url })
    }

    /// Nettoyage : jusqu'à 512 Ko de HTML, à faire sans tenir la base (TAY-52).
    pub(super) fn sanitize(&self) -> reader::Sanitized {
        let base = base_url(self.url.as_deref());
        reader::sanitize(self.content.as_deref().unwrap_or(""), base.as_ref())
    }
}

/// Contenu nettoyé d'un article enregistré.
pub(super) fn sanitized(db: &Database, id: i64) -> Result<reader::Sanitized, String> {
    Ok(RawContent::read(db, id)?.sanitize())
}

/// Ce que le lecteur lit en base pour un article, avant le nettoyage.
pub(super) struct Stored {
    raw: RawContent,
    view: ArticleView,
}

impl Stored {
    pub(super) fn read(db: &Database, id: i64) -> Result<Self, String> {
        let e = |e: crate::db::DbError| e.to_string();
        let raw = RawContent::read(db, id)?;
        let article = db
            .get_article(id)
            .map_err(e)?
            .ok_or_else(|| "cet article n'existe plus".to_owned())?;
        let view = ArticleView {
            video: crate::db::is_video(raw.url.as_deref()),
            article,
            content: Vec::new(),
            load_images: db.settings().map_err(e)?.load_images,
            summarizer: db.ai_settings().map_err(e)?.ready(),
            full_text: db.full_text(id).map_err(e)?,
            cves: db.article_cve_list(id).map_err(e)?,
            highlights: db.article_highlights(id).map_err(e)?,
        };
        Ok(Self { raw, view })
    }

    /// Article prêt pour le lecteur, et les adresses de ses images.
    pub(super) fn into_view(self) -> (ArticleView, Vec<Url>) {
        let sanitized = self.raw.sanitize();
        let view = ArticleView {
            content: sanitized.nodes,
            ..self.view
        };
        (view, sanitized.images)
    }
}

/// Article prêt pour le lecteur, et les adresses de ses images.
#[cfg(test)]
pub(super) fn view_of(db: &Database, id: i64) -> Result<(ArticleView, Vec<Url>), String> {
    Ok(Stored::read(db, id)?.into_view())
}

/// Ouvre un article dans le lecteur et le marque comme lu.
#[tauri::command(async)]
pub fn read_article(
    db: State<'_, AppDb>,
    images: State<'_, ArticleImages>,
    id: i64,
) -> Result<ArticleView, String> {
    let stored = {
        let db = lock(&db)?;
        db.set_read(id, true, now()).map_err(|e| e.to_string())?;
        Stored::read(&db, id)?
    };
    let (view, found) = stored.into_view();
    images.open(id, found);
    Ok(view)
}

/// Charge la n-ième image de l'article ouvert (la fenêtre ne donne qu'un
/// numéro) et la rend en binaire : son type, puis ses octets (`pack_image`). Sans le réglage général, il faut que
/// l'utilisateur l'ait demandé pour cet article (`requested`).
#[tauri::command]
pub async fn load_article_image(
    db: State<'_, AppDb>,
    net: State<'_, AppNet>,
    images: State<'_, ArticleImages>,
    article_id: i64,
    index: usize,
    requested: bool,
) -> Result<tauri::ipc::Response, String> {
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
        .map(tauri::ipc::Response::new)
        .map_err(|e| e.to_string())
}

/// Ouvre le n-ième lien d'un article dans le navigateur du système.
#[tauri::command(async)]
pub fn open_article_link<R: Runtime>(
    app: AppHandle<R>,
    db: State<'_, AppDb>,
    article_id: i64,
    index: usize,
) -> Result<(), String> {
    let raw = RawContent::read(&*lock(&db)?, article_id)?;
    let url = raw
        .sanitize()
        .links
        .get(index)
        .cloned()
        .ok_or_else(|| "lien introuvable".to_owned())?;
    let url = validate_open_url(url.as_str())?;
    app.opener()
        .open_url(url.as_str(), None::<&str>)
        .map_err(|_| "impossible d'ouvrir le navigateur".to_owned())
}
