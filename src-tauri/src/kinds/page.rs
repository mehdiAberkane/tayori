//! Page web suivie : une page sans flux et un sélecteur CSS qui désigne ses
//! liens d'articles. Chaque nouveau lien devient un article.
//!
//! La page est non fiable : on n'en garde que des adresses http(s) et du texte
//! brut. Aucun script n'est exécuté (la page est seulement analysée).

use scraper::{ElementRef, Html, Selector};
use serde::Serialize;
use url::Url;

use crate::db::NewArticle;
use crate::feeds::{MAX_PAGE_BYTES, clean_text, parse_preview};
use crate::net::{AddressPolicy, Fetch, NetError, fetch_preferring_https, parse_user_url};

/// Longueur maximale d'un sélecteur (en caractères).
pub const MAX_SELECTOR_CHARS: usize = 300;
/// Nombre maximal de liens gardés d'une page à chaque passage.
pub const MAX_PAGE_LINKS: usize = 200;
/// Nombre de liens montrés dans l'aperçu.
pub const PREVIEW_LINKS: usize = 10;

/// Lien d'article trouvé sur la page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageLink {
    pub url: String,
    pub title: String,
}

/// Aperçu d'une page suivie, avant de l'ajouter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PagePreview {
    /// Adresse finale de la page (après redirections).
    pub page_url: String,
    pub title: String,
    /// Les premiers liens trouvés, dans l'ordre de la page.
    pub links: Vec<PageLink>,
    /// Nombre total de liens trouvés (borné par `MAX_PAGE_LINKS`).
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageError {
    Net(NetError),
    EmptySelector,
    SelectorTooLong,
    InvalidSelector,
    /// L'adresse donnée est un flux : il faut l'ajouter comme flux.
    IsAFeed,
    /// Aucun lien d'article trouvé avec ce sélecteur.
    NoLinks {
        selector: String,
    },
}

impl std::fmt::Display for PageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PageError::Net(e) => e.fmt(f),
            PageError::EmptySelector => write!(f, "indiquez le sélecteur CSS des liens d'articles"),
            PageError::SelectorTooLong => write!(
                f,
                "sélecteur trop long ({MAX_SELECTOR_CHARS} caractères au plus)"
            ),
            PageError::InvalidSelector => write!(
                f,
                "sélecteur CSS invalide (exemple : « article h2 a » ou « .liste a »)"
            ),
            PageError::IsAFeed => write!(
                f,
                "cette adresse est un flux : ajoutez-la comme flux, pas comme page suivie"
            ),
            PageError::NoLinks { selector } => write!(
                f,
                "aucun lien d'article trouvé sur la page avec le sélecteur « {selector} » : \
                 la structure de la page a peut-être changé"
            ),
        }
    }
}

impl From<NetError> for PageError {
    fn from(e: NetError) -> Self {
        PageError::Net(e)
    }
}

/// Vérifie un sélecteur saisi et le renvoie nettoyé (espaces de bord retirés).
pub fn validate_selector(raw: &str) -> Result<String, PageError> {
    let selector = raw.trim();
    if selector.is_empty() {
        return Err(PageError::EmptySelector);
    }
    if selector.chars().count() > MAX_SELECTOR_CHARS {
        return Err(PageError::SelectorTooLong);
    }
    Selector::parse(selector).map_err(|_| PageError::InvalidSelector)?;
    Ok(selector.to_owned())
}

fn compile(selector: &str) -> Result<Selector, PageError> {
    Selector::parse(selector).map_err(|_| PageError::InvalidSelector)
}

/// Adresse de base des liens relatifs : `<base href>` s'il est en http(s).
fn base_of(doc: &Html, page_url: &Url) -> Url {
    Selector::parse("base[href]")
        .ok()
        .and_then(|sel| doc.select(&sel).next())
        .and_then(|el| el.value().attr("href"))
        .and_then(|href| page_url.join(href.trim()).ok())
        .filter(|u| matches!(u.scheme(), "http" | "https"))
        .unwrap_or_else(|| page_url.clone())
}

/// Le lien d'un élément trouvé : lui-même s'il est un `<a href>`, sinon le
/// premier `<a href>` qu'il contient.
fn anchor_of(el: ElementRef<'_>) -> Option<ElementRef<'_>> {
    if el.value().name() == "a" && el.value().attr("href").is_some() {
        return Some(el);
    }
    el.descendants()
        .filter_map(ElementRef::wrap)
        .find(|d| d.value().name() == "a" && d.value().attr("href").is_some())
}

/// Texte visible d'un élément : le contenu des scripts et styles est écarté.
fn visible_text(el: ElementRef<'_>) -> String {
    el.descendants()
        .filter_map(|node| {
            let text = node.value().as_text()?;
            let hidden = node.ancestors().any(|a| {
                a.value().as_element().is_some_and(|e| {
                    matches!(e.name(), "script" | "style" | "noscript" | "template")
                })
            });
            (!hidden).then(|| text.to_string())
        })
        .collect()
}

/// Titre d'un lien : le texte visible de l'élément trouvé, sinon les
/// attributs `title` ou `aria-label` du lien, sinon l'adresse.
fn title_of(el: ElementRef<'_>, anchor: ElementRef<'_>, url: &Url) -> String {
    let text = clean_text(&visible_text(el));
    if !text.is_empty() {
        return text;
    }
    ["title", "aria-label"]
        .iter()
        .filter_map(|attr| anchor.value().attr(attr))
        .map(clean_text)
        .find(|t| !t.is_empty())
        .unwrap_or_else(|| clean_text(url.as_str()))
}

/// Liens d'articles d'une page : adresses absolues en http(s), sans fragment,
/// sans doublon, dans l'ordre de la page. Un lien vers la page elle-même est
/// ignoré.
pub fn extract_links(
    html: &str,
    page_url: &Url,
    selector: &str,
) -> Result<Vec<PageLink>, PageError> {
    let selector = compile(selector)?;
    let doc = Html::parse_document(html);
    let base = base_of(&doc, page_url);
    let mut page_itself = page_url.clone();
    page_itself.set_fragment(None);

    let mut links: Vec<PageLink> = Vec::new();
    for el in doc.select(&selector) {
        let Some(anchor) = anchor_of(el) else {
            continue;
        };
        let Some(mut url) = anchor
            .value()
            .attr("href")
            .and_then(|href| base.join(href.trim()).ok())
            .filter(|u| matches!(u.scheme(), "http" | "https"))
        else {
            continue;
        };
        url.set_fragment(None);
        if url == page_itself || links.iter().any(|l| l.url == url.as_str()) {
            continue;
        }
        let title = title_of(el, anchor, &url);
        links.push(PageLink {
            url: url.into(),
            title,
        });
        if links.len() == MAX_PAGE_LINKS {
            break;
        }
    }
    Ok(links)
}

/// Titre de la page : `<title>`, sinon le nom d'hôte.
fn page_title(html: &str, page_url: &Url) -> String {
    let doc = Html::parse_document(html);
    Selector::parse("title")
        .ok()
        .and_then(|sel| doc.select(&sel).next())
        .map(|el| clean_text(&visible_text(el)))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| page_url.host_str().unwrap_or_default().to_owned())
}

/// Articles d'une page suivie : un par lien. Une page où le sélecteur ne
/// trouve plus rien est une erreur, pas une liste vide.
pub fn parse_articles(
    body: &[u8],
    page_url: &Url,
    selector: &str,
) -> Result<Vec<NewArticle>, PageError> {
    let html = String::from_utf8_lossy(body);
    let links = extract_links(&html, page_url, selector)?;
    if links.is_empty() {
        return Err(PageError::NoLinks {
            selector: selector.to_owned(),
        });
    }
    Ok(links
        .into_iter()
        .map(|link| NewArticle {
            guid: Some(link.url.clone()),
            url: Some(link.url),
            title: link.title,
            summary: None,
            author: None,
            published_at: None,
            content: None,
        })
        .collect())
}

/// Aperçu d'une page à suivre avec un sélecteur, avant de l'ajouter.
pub async fn preview<F: Fetch>(
    fetcher: &F,
    input: &str,
    selector: &str,
    policy: AddressPolicy,
) -> Result<PagePreview, PageError> {
    let selector = validate_selector(selector)?;
    let url = parse_user_url(input, policy)?;
    let page = fetch_preferring_https(fetcher, &url, MAX_PAGE_BYTES).await?;
    if parse_preview(&page.body, &page.url).is_some() {
        return Err(PageError::IsAFeed);
    }
    let html = String::from_utf8_lossy(&page.body);
    let links = extract_links(&html, &page.url, &selector)?;
    if links.is_empty() {
        return Err(PageError::NoLinks { selector });
    }
    Ok(PagePreview {
        page_url: page.url.to_string(),
        title: page_title(&html, &page.url),
        total: links.len(),
        links: links.into_iter().take(PREVIEW_LINKS).collect(),
    })
}
