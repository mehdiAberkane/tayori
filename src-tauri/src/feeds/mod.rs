//! Détection des flux d'un site et aperçu avant d'ajouter une source.
//!
//! Tout ce qui vient d'un flux ou d'une page est non fiable : on n'en garde que
//! du texte brut (balises retirées), et les adresses trouvées repassent par la
//! garde réseau avant d'être visitées.

mod lenient;

use feed_rs::model::{Entry, Feed, Text};
use scraper::{Html, Selector};
use serde::Serialize;
use url::Url;

use crate::db::NewArticle;
use crate::kinds::{forge, social, youtube};
use crate::net::{
    AddressPolicy, Fetch, NetError, check_url, fetch_preferring_https, parse_user_url,
};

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
/// Longueur du titre tiré du texte, pour un message qui n'en a pas.
const MAX_EXCERPT_CHARS: usize = 100;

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
    /// YouTube a renvoyé vers sa demande de consentement aux cookies.
    YouTubeConsent,
    /// La page de la chaîne YouTube ne donne pas son identifiant.
    YouTubeNoChannel,
}

impl std::fmt::Display for DiscoverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiscoverError::Net(e) => e.fmt(f),
            DiscoverError::NoFeedFound => write!(
                f,
                "aucun flux trouvé à cette adresse : essayez l'adresse du flux lui-même"
            ),
            DiscoverError::YouTubeConsent => write!(
                f,
                "YouTube demande d'accepter ses cookies avant de montrer la chaîne : \
                 collez plutôt l'adresse de la chaîne en /channel/UC…"
            ),
            DiscoverError::YouTubeNoChannel => write!(
                f,
                "chaîne YouTube introuvable : vérifiez l'adresse, ou collez celle en /channel/UC…"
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
    clean_text_max(raw, MAX_TITLE_CHARS)
}

/// Comme `clean_text`, avec une longueur maximale choisie.
pub(crate) fn clean_text_max(raw: &str, max_chars: usize) -> String {
    crate::html::visible_text(raw, max_chars)
}

fn text_of(text: Option<&Text>) -> String {
    text.map(|t| clean_text(&t.content)).unwrap_or_default()
}

/// Titre d'un article ; à défaut (message Mastodon ou Bluesky), le début de son
/// texte, coupé entre deux mots.
fn title_of(entry: &Entry) -> String {
    let title = text_of(entry.title.as_ref());
    if !title.is_empty() {
        return title;
    }
    let content = entry.content.as_ref().and_then(|c| c.body.as_deref());
    let summary = entry.summary.as_ref().map(|t| t.content.as_str());
    let text = [summary, content]
        .into_iter()
        .flatten()
        .map(clean_text)
        .find(|t| !t.is_empty())
        .unwrap_or_default();
    let Some((end, _)) = text.char_indices().nth(MAX_EXCERPT_CHARS) else {
        return text;
    };
    let cut = text[..end].rfind(' ').unwrap_or(end);
    format!("{}…", text[..cut].trim_end())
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
    let feed = lenient::parse(body)?;
    let mut entries: Vec<_> = feed
        .entries
        .iter()
        .map(|e| PreviewItem {
            title: title_of(e),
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
    feed_links_in(&crate::html::parse_document(html), page_url)
}

/// Comme `find_feed_links`, sur une page déjà analysée.
pub(crate) fn feed_links_in(doc: &Html, page_url: &Url) -> Vec<Url> {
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
    let profile = social::profile_url(input).map(String::from);
    let input = profile.as_deref().unwrap_or(input);
    match youtube::lookup(input) {
        youtube::Lookup::Feed(feed) => return youtube_preview(fetcher, &feed, policy).await,
        youtube::Lookup::ChannelPage(page) => {
            check_url(&page, policy)?;
            let fetched = fetcher.fetch(&page, MAX_PAGE_BYTES).await?;
            if youtube::is_consent_page(&fetched.url) {
                return Err(DiscoverError::YouTubeConsent);
            }
            let html = String::from_utf8_lossy(&fetched.body);
            let feed = youtube::channel_id_in(&html, &fetched.url)
                .and_then(|id| youtube::channel_feed(&id))
                .ok_or(DiscoverError::YouTubeNoChannel)?;
            return youtube_preview(fetcher, &feed, policy).await;
        }
        youtube::Lookup::NotYouTube => {}
    }
    let url = parse_user_url(input, policy)?;
    let page = fetch_preferring_https(fetcher, &url, MAX_PAGE_BYTES).await?;

    if let Some(preview) = parse_preview(&page.body, &page.url) {
        let others = forge::beside_commits(&page.url, preview.site_url.as_deref());
        let mut previews = preview_all(fetcher, others, policy).await;
        previews.push(preview);
        return Ok(previews);
    }

    let declared = find_feed_links(&String::from_utf8_lossy(&page.body), &page.url);
    let of_repo = forge::feed_urls(&page.url, &declared);
    // Les emplacements courants, seulement si rien d'autre ne répond.
    let common = if declared.is_empty() {
        common_feed_urls(&page.url)
    } else {
        Vec::new()
    };
    let first = if of_repo.is_empty() {
        declared
    } else {
        of_repo
    };
    for candidates in [first, common] {
        let previews = preview_all(fetcher, candidates, policy).await;
        if !previews.is_empty() {
            return Ok(previews);
        }
    }
    Err(DiscoverError::NoFeedFound)
}

/// Aperçus des adresses qui mènent bien à un flux.
async fn preview_all<F: Fetch>(
    fetcher: &F,
    candidates: Vec<Url>,
    policy: AddressPolicy,
) -> Vec<FeedPreview> {
    let mut previews: Vec<FeedPreview> = Vec::new();
    for candidate in candidates.into_iter().take(MAX_CANDIDATES) {
        // Une adresse trouvée dans la page est aussi suspecte que la page.
        if check_url(&candidate, policy).is_err() {
            continue;
        }
        let Ok(fetched) = fetch_preferring_https(fetcher, &candidate, MAX_FEED_BYTES).await else {
            continue;
        };
        if let Some(preview) = parse_preview(&fetched.body, &fetched.url)
            && !previews.iter().any(|p| p.feed_url == preview.feed_url)
        {
            previews.push(preview);
        }
    }
    previews
}

/// Aperçu du flux d'une chaîne YouTube, dont l'adresse a été construite.
async fn youtube_preview<F: Fetch>(
    fetcher: &F,
    feed: &Url,
    policy: AddressPolicy,
) -> Result<Vec<FeedPreview>, DiscoverError> {
    check_url(feed, policy)?;
    let fetched = match fetcher.fetch(feed, MAX_FEED_BYTES).await {
        Err(NetError::HttpStatus(404)) => return Err(DiscoverError::YouTubeNoChannel),
        other => other?,
    };
    if youtube::is_consent_page(&fetched.url) {
        return Err(DiscoverError::YouTubeConsent);
    }
    parse_preview(&fetched.body, &fetched.url)
        .map(|p| vec![p])
        .ok_or(DiscoverError::YouTubeNoChannel)
}

// --- Articles d'un flux --------------------------------------------------------

/// Nombre maximal d'articles gardés d'un même flux à chaque passage.
pub const MAX_ENTRIES_PER_FEED: usize = 500;
/// Longueur maximale du résumé en texte brut.
pub const MAX_SUMMARY_CHARS: usize = 500;
/// Taille maximale du contenu HTML gardé pour un article (octets).
pub const MAX_CONTENT_BYTES: usize = 512 * 1024;

/// Le flux n'a pas pu être lu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedParseError;

impl std::fmt::Display for FeedParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "le flux est illisible (ni RSS, ni Atom, ni JSON Feed valide)"
        )
    }
}

fn http_url(base: &Url, href: &str) -> Option<Url> {
    base.join(href.trim())
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https"))
}

/// Coupe une chaîne à `max` octets au plus, sur une frontière de caractère.
pub(crate) fn truncate_bytes(mut text: String, max: usize) -> String {
    if text.len() > max {
        let mut cut = max;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
    }
    text
}

fn non_empty(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

/// Articles d'un flux, prêts à enregistrer. Les textes sont réduits à du texte
/// brut ; le contenu HTML est gardé brut (borné), pour être nettoyé à l'affichage.
pub fn parse_articles(body: &[u8], feed_url: &Url) -> Result<Vec<NewArticle>, FeedParseError> {
    let feed = lenient::parse(body).ok_or(FeedParseError)?;
    Ok(feed
        .entries
        .into_iter()
        .take(MAX_ENTRIES_PER_FEED)
        .map(|entry| {
            let link = entry
                .links
                .iter()
                .filter(|l| l.rel.as_deref().is_none_or(|r| r == "alternate"))
                .chain(entry.links.iter())
                .find_map(|l| http_url(feed_url, &l.href))
                // RSS : un guid qui est une adresse sert de lien.
                .or_else(|| {
                    Url::parse(entry.id.trim())
                        .ok()
                        .filter(|u| matches!(u.scheme(), "http" | "https"))
                });
            let content = entry
                .content
                .as_ref()
                .and_then(|c| c.body.clone())
                .or_else(|| entry.summary.as_ref().map(|t| t.content.clone()))
                .and_then(non_empty);
            let image = image::entry_image(
                &entry,
                content.as_deref(),
                link.as_ref().unwrap_or(feed_url),
            );
            let content = content
                .or_else(|| {
                    let is_video = link.as_ref().is_some_and(youtube::is_video);
                    media::description(&entry, image.as_deref().filter(|_| is_video))
                })
                .map(|c| truncate_bytes(c, MAX_CONTENT_BYTES));
            let summary_raw = entry
                .summary
                .as_ref()
                .map(|t| t.content.as_str())
                .or(content.as_deref());
            NewArticle {
                guid: non_empty(entry.id.trim().to_owned()),
                url: link.map(String::from),
                title: title_of(&entry),
                summary: summary_raw
                    .map(|s| clean_text_max(s, MAX_SUMMARY_CHARS))
                    .and_then(non_empty),
                author: entry
                    .authors
                    .first()
                    .and_then(|a| a.name.as_deref())
                    .map(clean_text)
                    .and_then(non_empty),
                published_at: entry
                    .published
                    .as_ref()
                    .or(entry.updated.as_ref())
                    .map(|d| d.timestamp().as_second()),
                content,
                image,
                advisory: None,
                affected: Vec::new(),
            }
        })
        .collect())
}

mod image;
mod media;
pub use image::MAX_IMAGE_URL_BYTES;

#[cfg(test)]
mod tests;
