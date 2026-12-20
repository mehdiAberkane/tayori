//! Image d'un article, pour l'affichage en cartes (TAY-73). Seule l'adresse
//! est gardée, en https : rien n'est téléchargé à la lecture du flux.

use feed_rs::model::Entry;
use scraper::Selector;
use url::Url;

use crate::reader::image_target;

/// Longueur maximale d'une adresse d'image gardée.
pub const MAX_IMAGE_URL_BYTES: usize = 2048;
/// Les premières balises `<img>` du contenu regardées, au plus.
const MAX_CONTENT_IMAGES: usize = 5;
const IMAGE_EXTENSIONS: [&str; 6] = [".jpg", ".jpeg", ".png", ".gif", ".webp", ".avif"];

fn accept(raw: &str, base: &Url) -> Option<String> {
    image_target(raw, Some(base))
        .map(String::from)
        .filter(|u| u.len() <= MAX_IMAGE_URL_BYTES)
}

fn looks_like_image(url: &str) -> bool {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    IMAGE_EXTENSIONS.iter().any(|ext| path.ends_with(ext))
}

/// L'image annoncée par le flux (vignette, média, pièce jointe), sinon la
/// première image du contenu. `base` : adresse de l'article, ou du flux.
pub fn entry_image(entry: &Entry, content: Option<&str>, base: &Url) -> Option<String> {
    let thumbnails = entry
        .media
        .iter()
        .flat_map(|m| &m.thumbnails)
        .map(|t| t.image.uri.as_str());
    let media = entry.media.iter().flat_map(|m| &m.content).filter_map(|c| {
        let url = c.url.as_ref()?.as_str();
        let typed = c.content_type.as_ref().map(|t| t.to_string());
        match typed {
            Some(t) if t.starts_with("image/") => Some(url),
            None if looks_like_image(url) => Some(url),
            _ => None,
        }
    });
    let enclosures = entry
        .links
        .iter()
        .filter(|l| l.rel.as_deref() == Some("enclosure"))
        .filter(|l| {
            l.media_type
                .as_deref()
                .map_or_else(|| looks_like_image(&l.href), |t| t.starts_with("image/"))
        })
        .map(|l| l.href.as_str());
    thumbnails
        .chain(media)
        .chain(enclosures)
        .find_map(|raw| accept(raw, base))
        .or_else(|| content.and_then(|html| first_content_image(html, base)))
}

fn first_content_image(html: &str, base: &Url) -> Option<String> {
    if !html.contains("<img") && !html.contains("<IMG") {
        return None;
    }
    let selector = Selector::parse("img[src]").ok()?;
    let doc = crate::html::parse_fragment(html);
    doc.select(&selector)
        .take(MAX_CONTENT_IMAGES)
        .filter_map(|img| img.value().attr("src"))
        .find_map(|src| accept(src, base))
}
