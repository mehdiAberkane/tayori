//! Lecteur intégré : le contenu HTML d'un flux devient un arbre de nœuds en
//! liste blanche, que la fenêtre construit elle-même (jamais d'`innerHTML`).
//!
//! - Seules les balises de mise en forme du texte passent ; scripts, styles,
//!   cadres, formulaires, SVG… disparaissent avec leur contenu, les autres
//!   balises sont remplacées par leur contenu.
//! - Aucun attribut n'est recopié : un lien garde son adresse (http(s)
//!   seulement, sinon il devient du texte) et une image son texte alternatif.
//! - Liens et images sont numérotés : la fenêtre ne donne qu'un numéro, Rust
//!   relit l'adresse dans le contenu enregistré.

pub mod full_text;
pub mod images;

use scraper::{ElementRef, Node as HtmlNode};
use serde::Serialize;
use url::Url;

use crate::net::{AddressPolicy, Fetch, NetError, check_url};

/// Taille maximale d'une image chargée.
pub const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
/// Garde-fous sur la taille de l'arbre rendu.
const MAX_NODES: usize = 20_000;
const MAX_DEPTH: usize = 48;
/// Nombre d'images gardées par article ; les suivantes laissent leur texte alternatif.
pub const MAX_IMAGES: usize = 50;

/// Nœud du contenu nettoyé.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Node {
    Text {
        text: String,
    },
    Element {
        tag: &'static str,
        children: Vec<Node>,
    },
    /// Lien vers une adresse http(s) ; ouvert dans le navigateur du système.
    Link {
        index: usize,
        href: String,
        children: Vec<Node>,
    },
    /// Image https, chargée par Rust à la demande (`index`).
    Image {
        index: usize,
        alt: String,
    },
}

/// Balises gardées, avec leur nom normalisé.
fn allowed(tag: &str) -> Option<&'static str> {
    Some(match tag {
        "p" => "p",
        "br" => "br",
        "hr" => "hr",
        "h1" => "h1",
        "h2" => "h2",
        "h3" => "h3",
        "h4" => "h4",
        "h5" => "h5",
        "h6" => "h6",
        "ul" => "ul",
        "ol" => "ol",
        "li" => "li",
        "dl" => "dl",
        "dt" => "dt",
        "dd" => "dd",
        "blockquote" | "q" => "blockquote",
        "pre" => "pre",
        "code" | "kbd" | "samp" | "tt" => "code",
        "em" | "i" | "cite" | "dfn" | "var" => "em",
        "strong" | "b" => "strong",
        "u" | "ins" => "u",
        "s" | "del" | "strike" => "s",
        "sub" => "sub",
        "sup" => "sup",
        "small" => "small",
        "mark" => "mark",
        "figure" => "figure",
        "figcaption" => "figcaption",
        "table" => "table",
        "thead" => "thead",
        "tbody" => "tbody",
        "tfoot" => "tfoot",
        "tr" => "tr",
        "th" => "th",
        "td" => "td",
        "caption" => "caption",
        "div" | "section" | "article" | "header" | "footer" | "main" | "aside" | "center"
        | "details" | "summary" | "address" => "div",
        _ => return None,
    })
}

/// Balises supprimées avec tout leur contenu.
fn dropped(tag: &str) -> bool {
    matches!(
        tag,
        "script"
            | "style"
            | "iframe"
            | "frame"
            | "frameset"
            | "object"
            | "embed"
            | "applet"
            | "form"
            | "input"
            | "button"
            | "select"
            | "textarea"
            | "option"
            | "noscript"
            | "template"
            | "svg"
            | "math"
            | "canvas"
            | "video"
            | "audio"
            | "source"
            | "track"
            | "head"
            | "title"
            | "meta"
            | "link"
            | "base"
            | "dialog"
            | "portal"
            | "map"
            | "area"
    )
}

/// Adresse de lien acceptée : http(s), sans identifiants, résolue par rapport
/// à l'adresse de l'article.
pub fn link_target(raw: &str, base: Option<&Url>) -> Option<Url> {
    let url = match base {
        Some(base) => base.join(raw.trim()).ok()?,
        None => Url::parse(raw.trim()).ok()?,
    };
    let ok = matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none();
    ok.then_some(url)
}

/// Adresse d'image acceptée : https seulement.
pub fn image_target(raw: &str, base: Option<&Url>) -> Option<Url> {
    link_target(raw, base).filter(|u| u.scheme() == "https")
}

struct Walker<'a> {
    base: Option<&'a Url>,
    links: Vec<Url>,
    images: Vec<Url>,
    nodes: usize,
}

impl Walker<'_> {
    fn children(&mut self, el: ElementRef<'_>, depth: usize) -> Vec<Node> {
        let mut out = Vec::new();
        for child in el.children() {
            if self.nodes >= MAX_NODES {
                break;
            }
            match child.value() {
                HtmlNode::Text(text) => {
                    self.nodes += 1;
                    push_text(&mut out, text);
                }
                HtmlNode::Element(_) => {
                    if let Some(child) = ElementRef::wrap(child) {
                        out.extend(self.element(child, depth + 1));
                    }
                }
                // Commentaires, doctype, instructions : ignorés.
                _ => {}
            }
        }
        out
    }

    fn element(&mut self, el: ElementRef<'_>, depth: usize) -> Vec<Node> {
        let name = el.value().name();
        if dropped(name) || depth > MAX_DEPTH {
            return Vec::new();
        }
        self.nodes += 1;
        match name {
            "a" => {
                let children = self.children(el, depth);
                match el
                    .value()
                    .attr("href")
                    .and_then(|h| link_target(h, self.base))
                {
                    Some(url) => {
                        self.links.push(url.clone());
                        vec![Node::Link {
                            index: self.links.len() - 1,
                            href: url.into(),
                            children,
                        }]
                    }
                    // Lien refusé (javascript:, mailto:…) : son texte reste.
                    None => children,
                }
            }
            "img" => {
                let alt = crate::feeds::clean_text(el.value().attr("alt").unwrap_or(""));
                // `data-src` : la vraie adresse d'une image que la page charge
                // par script, en montrant d'abord une image vide.
                let target = ["src", "data-src"]
                    .iter()
                    .filter(|_| self.images.len() < MAX_IMAGES)
                    .filter_map(|name| el.value().attr(name))
                    .find_map(|s| image_target(s, self.base));
                match target {
                    Some(url) => {
                        self.images.push(url);
                        vec![Node::Image {
                            index: self.images.len() - 1,
                            alt,
                        }]
                    }
                    None if alt.is_empty() => Vec::new(),
                    None => vec![Node::Text {
                        text: format!("[{alt}]"),
                    }],
                }
            }
            _ => {
                let children = self.children(el, depth);
                match allowed(name) {
                    Some(tag) => vec![Node::Element { tag, children }],
                    None => children,
                }
            }
        }
    }
}

fn push_text(out: &mut Vec<Node>, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(Node::Text { text: last }) = out.last_mut() {
        last.push_str(text);
    } else {
        out.push(Node::Text {
            text: text.to_owned(),
        });
    }
}

/// Contenu nettoyé, avec les adresses des liens et des images dans l'ordre
/// de leurs numéros.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sanitized {
    pub nodes: Vec<Node>,
    pub links: Vec<Url>,
    pub images: Vec<Url>,
}

/// Nettoie un contenu HTML de flux. `base` : adresse de l'article, pour les
/// liens et images relatifs.
pub fn sanitize(html: &str, base: Option<&Url>) -> Sanitized {
    sanitize_element(crate::html::parse_fragment(html).root_element(), base)
}

/// Nettoie le contenu d'un élément d'un arbre déjà lu.
fn sanitize_element(el: ElementRef<'_>, base: Option<&Url>) -> Sanitized {
    let mut walker = Walker {
        base,
        links: Vec::new(),
        images: Vec::new(),
        nodes: 0,
    };
    let nodes = walker.children(el, 0);
    Sanitized {
        nodes,
        links: walker.links,
        images: walker.images,
    }
}

/// Type d'image reconnu à ses premiers octets (pas au type annoncé). SVG
/// exclu : il peut contenir du script.
pub fn sniff_image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" && &bytes[8..12] == b"avif" {
        Some("image/avif")
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageError {
    NotHttps,
    Net(NetError),
    NotAnImage,
    /// L'article n'est plus ouvert, ou n'a pas cette image.
    NotOpen,
    /// Trop d'octets déjà chargés pour cet article.
    BudgetSpent,
}

impl std::fmt::Display for ImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImageError::NotHttps => write!(f, "image refusée : https seulement"),
            ImageError::Net(e) => write!(f, "image indisponible : {e}"),
            ImageError::NotAnImage => write!(f, "image refusée : format non reconnu"),
            ImageError::NotOpen => write!(f, "image introuvable dans l'article ouvert"),
            ImageError::BudgetSpent => write!(f, "trop d'images lourdes dans cet article"),
        }
    }
}

/// Télécharge une image. Mêmes garde-fous réseau que les flux.
async fn fetch_image<F: Fetch>(fetcher: &F, url: &Url) -> Result<Vec<u8>, ImageError> {
    if url.scheme() != "https" {
        return Err(ImageError::NotHttps);
    }
    check_url(url, AddressPolicy::default()).map_err(ImageError::Net)?;
    let fetched = fetcher
        .fetch(url, MAX_IMAGE_BYTES)
        .await
        .map_err(ImageError::Net)?;
    Ok(fetched.body)
}

/// Octets d'une vignette de carte, au plus (TAY-73).
pub const MAX_THUMBNAIL_BYTES: usize = 3 * 1024 * 1024;

/// Vignette d'une carte du fil : https seulement, même contrôle réseau que les
/// flux, format reconnu à ses premiers octets, puis prête à partir en binaire.
pub async fn load_thumbnail<F: Fetch>(fetcher: &F, url: &Url) -> Result<Vec<u8>, ImageError> {
    if url.scheme() != "https" {
        return Err(ImageError::NotHttps);
    }
    check_url(url, AddressPolicy::default()).map_err(ImageError::Net)?;
    let fetched = fetcher
        .fetch(url, MAX_THUMBNAIL_BYTES)
        .await
        .map_err(ImageError::Net)?;
    pack_image(fetched.body)
}

/// Une image reconnue, prête à partir en binaire vers la fenêtre : la longueur
/// de son type (un octet), son type, puis ses octets. La fenêtre en fait une
/// adresse `blob:` ; une adresse `data:` en base64 prenait jusqu'à 40 Mo de
/// chaînes dans sa mémoire (TAY-59).
fn pack_image(mut body: Vec<u8>) -> Result<Vec<u8>, ImageError> {
    let mime = sniff_image(&body).ok_or(ImageError::NotAnImage)?;
    let mut head = Vec::with_capacity(1 + mime.len());
    head.push(u8::try_from(mime.len()).map_err(|_| ImageError::NotAnImage)?);
    head.extend_from_slice(mime.as_bytes());
    body.splice(0..0, head);
    Ok(body)
}

#[cfg(test)]
mod tests;
