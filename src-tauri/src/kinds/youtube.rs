//! Chaîne YouTube : construit l'adresse du flux officiel de YouTube
//! (`/feeds/videos.xml`) à partir de ce que l'utilisateur colle : adresse de
//! chaîne, `@pseudo`, ancienne adresse `/user/…` ou playlist.
//!
//! Quand l'identifiant de la chaîne n'est pas dans l'adresse (`@pseudo`,
//! `/c/…`), il est lu dans la page de la chaîne.

use scraper::Selector;
use url::Url;

use crate::feeds::feed_links_in;

const FEED_BASE: &str = "https://www.youtube.com/feeds/videos.xml";

/// Ce que l'adresse saisie donne côté YouTube.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    /// L'adresse du flux se déduit de la saisie, sans requête.
    Feed(Url),
    /// Il faut lire cette page de chaîne pour trouver son identifiant.
    ChannelPage(Url),
    /// Ce n'est pas une adresse de chaîne YouTube.
    NotYouTube,
}

fn is_youtube_host(host: &str) -> bool {
    matches!(host, "youtube.com" | "www.youtube.com" | "m.youtube.com")
}

/// Identifiant de chaîne : « UC » suivi de 22 caractères.
fn is_channel_id(id: &str) -> bool {
    id.len() == 24
        && id.starts_with("UC")
        && id[2..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Nom d'utilisateur, pseudo ou identifiant de playlist raisonnable.
fn is_simple_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn feed_url(param: &str, value: &str) -> Url {
    let mut url = Url::parse(FEED_BASE).expect("adresse fixe valide");
    url.query_pairs_mut().append_pair(param, value);
    url
}

/// Adresse du flux d'une chaîne d'après son identifiant.
pub fn channel_feed(channel_id: &str) -> Option<Url> {
    is_channel_id(channel_id).then(|| feed_url("channel_id", channel_id))
}

/// Reconnaît une chaîne YouTube dans la saisie de l'utilisateur.
pub fn lookup(input: &str) -> Lookup {
    let input = input.trim();
    if let Some(handle) = input.strip_prefix('@') {
        if is_simple_name(handle) {
            return Lookup::ChannelPage(
                Url::parse(&format!("https://www.youtube.com/@{handle}")).expect("adresse valide"),
            );
        }
        return Lookup::NotYouTube;
    }
    let with_scheme = if input.contains("://") {
        input.to_owned()
    } else {
        format!("https://{input}")
    };
    let Ok(url) = Url::parse(&with_scheme) else {
        return Lookup::NotYouTube;
    };
    if !matches!(url.scheme(), "http" | "https") || !url.host_str().is_some_and(is_youtube_host) {
        return Lookup::NotYouTube;
    }
    let segments: Vec<&str> = url
        .path_segments()
        .map(|s| s.filter(|p| !p.is_empty()).collect())
        .unwrap_or_default();
    match segments.as_slice() {
        ["channel", id, ..] => channel_feed(id).map_or(Lookup::NotYouTube, Lookup::Feed),
        ["user", name, ..] if is_simple_name(name) => Lookup::Feed(feed_url("user", name)),
        ["playlist"] => url
            .query_pairs()
            .find(|(k, _)| k == "list")
            .filter(|(_, v)| is_simple_name(v))
            .map_or(Lookup::NotYouTube, |(_, v)| {
                Lookup::Feed(feed_url("playlist_id", &v))
            }),
        [handle, ..] if handle.starts_with('@') && is_simple_name(&handle[1..]) => {
            Lookup::ChannelPage(
                Url::parse(&format!("https://www.youtube.com/{handle}")).expect("adresse valide"),
            )
        }
        ["c", name, ..] if is_simple_name(name) => Lookup::ChannelPage(
            Url::parse(&format!("https://www.youtube.com/c/{name}")).expect("adresse valide"),
        ),
        _ => Lookup::NotYouTube,
    }
}

/// Adresse d'une vidéo (`/watch`, `/shorts/…`, `/live/…`, `youtu.be/…`) : sa
/// page n'a pas de texte à charger, elle se regarde dans le navigateur (TAY-77).
pub fn is_video(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let mut segments = url
        .path_segments()
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty());
    let (first, second) = (segments.next(), segments.next());
    match first {
        Some(_) if host == "youtu.be" => true,
        _ if !is_youtube_host(host) => false,
        Some("watch") => url.query_pairs().any(|(k, v)| k == "v" && !v.is_empty()),
        Some("shorts" | "live") => second.is_some(),
        _ => false,
    }
}

/// La page a été redirigée vers la demande de consentement aux cookies.
pub fn is_consent_page(url: &Url) -> bool {
    url.host_str()
        .is_some_and(|h| h == "consent.youtube.com" || h == "consent.google.com")
}

/// Identifiant de la chaîne lu dans sa page : flux déclaré, adresse
/// canonique ou métadonnée `itemprop`.
pub fn channel_id_in(html: &str, page_url: &Url) -> Option<String> {
    let doc = crate::html::parse_document(html);
    let from_feed = feed_links_in(&doc, page_url).into_iter().find_map(|u| {
        u.query_pairs()
            .find(|(k, _)| k == "channel_id")
            .map(|(_, v)| v.into_owned())
    });
    let attr = |css: &str, name: &str| -> Option<String> {
        let sel = Selector::parse(css).ok()?;
        doc.select(&sel)
            .find_map(|el| el.value().attr(name).map(str::to_owned))
    };
    let from_canonical = || {
        attr("link[rel=canonical][href]", "href")
            .and_then(|href| page_url.join(&href).ok())
            .and_then(|u| {
                let segments: Vec<String> = u.path_segments()?.map(str::to_owned).collect();
                match segments.as_slice() {
                    [first, id, ..] if first == "channel" => Some(id.clone()),
                    _ => None,
                }
            })
    };
    let from_meta = || {
        attr("meta[itemprop=identifier][content]", "content")
            .or_else(|| attr("meta[itemprop=channelId][content]", "content"))
    };
    from_feed
        .or_else(from_canonical)
        .or_else(from_meta)
        .filter(|id| is_channel_id(id))
}
