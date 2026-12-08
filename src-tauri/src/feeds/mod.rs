//! Détection des flux d'un site et aperçu avant d'ajouter une source.
//!
//! Tout ce qui vient d'un flux ou d'une page est non fiable : on n'en garde que
//! du texte brut (balises retirées), et les adresses trouvées repassent par la
//! garde réseau avant d'être visitées.

use feed_rs::model::{Feed, Text};
use scraper::{Html, Selector};
use serde::Serialize;
use url::Url;

use crate::net::{AddressPolicy, Fetch, NetError, check_url, parse_user_url};

/// Taille maximale d'une page web lue pour y chercher des flux.
pub const MAX_PAGE_BYTES: usize = 5 * 1024 * 1024;
/// Taille maximale d'un flux.
pub const MAX_FEED_BYTES: usize = 10 * 1024 * 1024;
/// Nombre d'articles montrés dans l'aperçu.
pub const PREVIEW_ITEMS: usize = 3;
/// Nombre maximal de flux candidats essayés pour une page.
const MAX_CANDIDATES: usize = 8;
/// Longueur maximale d'un titre gardé (en caractères).
const MAX_TITLE_CHARS: usize = 300;

/// Emplacements essayés quand une page ne déclare aucun flux.
const COMMON_FEED_PATHS: &[&str] = &[
    "/feed",
    "/rss",
    "/atom.xml",
    "/feed.xml",
    "/rss.xml",
    "/index.xml",
    "/feed.json",
];

/// Types annoncés par `<link rel="alternate" type="…">` pour un flux.
const FEED_LINK_TYPES: &[&str] = &[
    "application/rss+xml",
    "application/atom+xml",
    "application/feed+json",
    "application/json",
    "application/rdf+xml",
    "application/xml",
    "text/xml",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewItem {
    pub title: String,
    /// Secondes Unix.
    pub published_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedPreview {
    pub feed_url: String,
    pub title: String,
    pub site_url: Option<String>,
    pub items: Vec<PreviewItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoverError {
    Net(NetError),
    /// La page a été lue, mais aucun flux n'a été trouvé.
    NoFeedFound,
}

impl std::fmt::Display for DiscoverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiscoverError::Net(e) => e.fmt(f),
            DiscoverError::NoFeedFound => write!(
                f,
                "aucun flux trouvé à cette adresse : essayez l'adresse du flux lui-même"
            ),
        }
    }
}

impl From<NetError> for DiscoverError {
    fn from(e: NetError) -> Self {
        DiscoverError::Net(e)
    }
}

/// Texte brut, espaces regroupés, longueur bornée.
pub(crate) fn clean_text(raw: &str) -> String {
    let text = if raw.contains('<') {
        // Texte visible seulement : le contenu des scripts et styles est écarté.
        let fragment = Html::parse_fragment(raw);
        fragment
            .root_element()
            .descendants()
            .filter_map(|node| {
                let text = node.value().as_text()?;
                let hidden = node.ancestors().any(|a| {
                    a.value().as_element().is_some_and(|el| {
                        matches!(el.name(), "script" | "style" | "noscript" | "template")
                    })
                });
                (!hidden).then(|| text.to_string())
            })
            .collect::<String>()
    } else {
        raw.to_owned()
    };
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(MAX_TITLE_CHARS).collect()
}

fn text_of(text: Option<&Text>) -> String {
    text.map(|t| clean_text(&t.content)).unwrap_or_default()
}

/// Adresse du site d'un flux : son lien « alternate » ou, à défaut, son
/// premier lien http(s).
fn site_url_of(feed: &Feed, feed_url: &Url) -> Option<String> {
    let links = || {
        feed.links
            .iter()
            .filter_map(|l| feed_url.join(&l.href).ok())
    };
    feed.links
        .iter()
        .filter(|l| l.rel.as_deref().is_none_or(|r| r == "alternate"))
        .filter_map(|l| feed_url.join(&l.href).ok())
        .chain(links())
        .find(|u| matches!(u.scheme(), "http" | "https") && u != feed_url)
        .map(String::from)
}

/// Analyse un flux (RSS, Atom, JSON Feed) ; `None` si ce n'en est pas un.
pub fn parse_preview(body: &[u8], feed_url: &Url) -> Option<FeedPreview> {
    let feed = feed_rs::parser::parse(body).ok()?;
    let mut entries: Vec<_> = feed
        .entries
        .iter()
        .map(|e| PreviewItem {
            title: text_of(e.title.as_ref()),
            published_at: e
                .published
                .as_ref()
                .or(e.updated.as_ref())
                .map(|d| d.timestamp().as_second()),
        })
        .collect();
    // Du plus récent au plus ancien ; les articles sans date gardent leur ordre.
    entries.sort_by_key(|item| std::cmp::Reverse(item.published_at));
    entries.truncate(PREVIEW_ITEMS);

    let title = text_of(feed.title.as_ref());
    let site_url = site_url_of(&feed, feed_url);
    let title = if title.is_empty() {
        feed_url.host_str().unwrap_or_default().to_owned()
    } else {
        title
    };
    Some(FeedPreview {
        feed_url: feed_url.to_string(),
        title,
        site_url,
        items: entries,
    })
}

/// Flux déclarés par une page HTML (`<link rel="alternate" type="…">`),
/// adresses rendues absolues, dans l'ordre de la page, sans doublon.
pub fn find_feed_links(html: &str, page_url: &Url) -> Vec<Url> {
    let doc = Html::parse_document(html);
    let base = Selector::parse("base[href]")
        .ok()
        .and_then(|sel| doc.select(&sel).next())
        .and_then(|el| el.value().attr("href"))
        .and_then(|href| page_url.join(href).ok())
        .filter(|u| matches!(u.scheme(), "http" | "https"))
        .unwrap_or_else(|| page_url.clone());
    let Ok(selector) = Selector::parse("link[href]") else {
        return Vec::new();
    };
    let mut found: Vec<Url> = Vec::new();
    for link in doc.select(&selector) {
        let el = link.value();
        let is_alternate = el.attr("rel").is_some_and(|rel| {
            rel.split_ascii_whitespace()
                .any(|r| r.eq_ignore_ascii_case("alternate"))
        });
        let is_feed_type = el.attr("type").is_some_and(|t| {
            let t = t.trim().to_ascii_lowercase();
            FEED_LINK_TYPES.contains(&t.as_str())
        });
        if !(is_alternate && is_feed_type) {
            continue;
        }
        let Some(url) = el.attr("href").and_then(|h| base.join(h.trim()).ok()) else {
            continue;
        };
        if matches!(url.scheme(), "http" | "https") && !found.contains(&url) {
            found.push(url);
        }
    }
    found
}

/// Emplacements courants à essayer pour un site, à partir de sa racine.
pub fn common_feed_urls(page_url: &Url) -> Vec<Url> {
    COMMON_FEED_PATHS
        .iter()
        .filter_map(|path| page_url.join(path).ok())
        .collect()
}

/// Trouve les flux à partir d'une adresse saisie : adresse d'un flux ou d'un site.
pub async fn discover<F: Fetch>(
    fetcher: &F,
    input: &str,
    policy: AddressPolicy,
) -> Result<Vec<FeedPreview>, DiscoverError> {
    let url = parse_user_url(input, policy)?;
    let page = fetcher.fetch(&url, MAX_PAGE_BYTES).await?;

    if let Some(preview) = parse_preview(&page.body, &page.url) {
        return Ok(vec![preview]);
    }

    let html = String::from_utf8_lossy(&page.body);
    let declared = find_feed_links(&html, &page.url);
    let candidates = if declared.is_empty() {
        common_feed_urls(&page.url)
    } else {
        declared
    };

    let mut previews: Vec<FeedPreview> = Vec::new();
    for candidate in candidates.into_iter().take(MAX_CANDIDATES) {
        // Une adresse trouvée dans la page est aussi suspecte que la page.
        if check_url(&candidate, policy).is_err() {
            continue;
        }
        let Ok(fetched) = fetcher.fetch(&candidate, MAX_FEED_BYTES).await else {
            continue;
        };
        if let Some(preview) = parse_preview(&fetched.body, &fetched.url)
            && !previews.iter().any(|p| p.feed_url == preview.feed_url)
        {
            previews.push(preview);
        }
    }
    if previews.is_empty() {
        Err(DiscoverError::NoFeedFound)
    } else {
        Ok(previews)
    }
}

#[cfg(test)]
mod tests;
