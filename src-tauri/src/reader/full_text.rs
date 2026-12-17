//! Article entier : retrouve le texte d'un article dans sa page web, pour les
//! flux qui n'en donnent qu'un extrait.
//!
//! La page est non fiable. Seul le HTML en liste blanche du lecteur en est
//! gardé, avec la même borne de taille que le contenu d'un flux ; il est
//! nettoyé à nouveau à chaque lecture, comme lui.

use std::collections::HashMap;

use ego_tree::{NodeId, iter::Edge};
use scraper::{ElementRef, Html, Node as HtmlNode};
use url::Url;

use super::{Node, Sanitized, sanitize_element};
use crate::feeds::{MAX_CONTENT_BYTES, MAX_PAGE_BYTES, clean_text, clean_text_max, truncate_bytes};
use crate::html::{is_hidden, parse_document};
use crate::net::{AddressPolicy, Fetch, NetError, check_url, fetch_preferring_https};

/// En dessous, ce n'est pas un article : page vide, refus, page faite par script.
const MIN_CHARS: usize = 200;
/// Un morceau de texte plus court est un menu, une date, un bouton : il ne dit
/// pas où est l'article.
const MIN_RUN_CHARS: usize = 40;
/// Texte compté au plus pour comparer la page et le flux.
const MAX_COMPARED_CHARS: usize = MAX_CONTENT_BYTES;
/// Octets de la page où chercher l'encodage annoncé (celui des navigateurs).
const CHARSET_WINDOW: usize = 1024;

/// Classes et identifiants (entiers) de ce qui entoure un article.
const SURROUNDINGS: &[&str] = &[
    "breadcrumb",
    "breadcrumbs",
    "comment-list",
    "commentlist",
    "comments",
    "comments-area",
    "cookie-banner",
    "disqus_thread",
    "newsletter",
    "post-navigation",
    "related",
    "related-articles",
    "related-posts",
    "respond",
    "share",
    "share-buttons",
    "sharedaddy",
    "sidebar",
    "social-share",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FullTextError {
    Net(NetError),
    /// La réponse n'est pas une page web (PDF, image…).
    NotAPage,
    NotFound,
    /// La page ne donne pas plus de texte que le flux.
    NothingMore,
}

impl std::fmt::Display for FullTextError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FullTextError::Net(e) => e.fmt(f),
            FullTextError::NotAPage => write!(f, "cette adresse ne donne pas une page web"),
            FullTextError::NotFound => write!(
                f,
                "le texte de l'article n'a pas été trouvé sur la page : \
                 elle est peut-être réservée aux abonnés ou affichée par un script"
            ),
            FullTextError::NothingMore => {
                write!(f, "la page ne donne pas plus de texte que le flux")
            }
        }
    }
}

/// Va chercher la page d'un article. Mêmes garde-fous réseau que les flux.
pub async fn fetch_page<F: Fetch>(
    fetcher: &F,
    url: &Url,
) -> Result<crate::net::Fetched, FullTextError> {
    check_url(url, AddressPolicy::default()).map_err(FullTextError::Net)?;
    let page = fetch_preferring_https(fetcher, url, MAX_PAGE_BYTES)
        .await
        .map_err(FullTextError::Net)?;
    let is_page = page.content_type.as_deref().is_none_or(|t| {
        let t = t.to_ascii_lowercase();
        t.contains("html") || t.starts_with("text/plain")
    });
    if is_page {
        Ok(page)
    } else {
        Err(FullTextError::NotAPage)
    }
}

/// HTML de l'article contenu dans une page, à ranger à la place de l'extrait
/// `known`. `title` : titre de l'article, déjà affiché par le lecteur.
pub fn extract(
    body: &[u8],
    content_type: Option<&str>,
    page_url: &Url,
    title: &str,
    known: &str,
) -> Result<String, FullTextError> {
    let mut doc = parse_document(&decode(body, content_type));
    let base = crate::kinds::page::base_of(&doc, page_url);
    remove_surroundings(&mut doc, title);
    let article = find_article(&doc).ok_or(FullTextError::NotFound)?;
    let html = truncate_bytes(
        to_html(&sanitize_element(article, Some(&base))),
        MAX_CONTENT_BYTES,
    );
    let chars = |html: &str| clean_text_max(html, MAX_COMPARED_CHARS).chars().count();
    let found = chars(&html);
    if found < MIN_CHARS {
        return Err(FullTextError::NotFound);
    }
    // Une date ou une signature en plus ne valent pas un remplacement.
    if found * 10 <= chars(known) * 11 {
        return Err(FullTextError::NothingMore);
    }
    Ok(html)
}

/// Texte d'une page : encodage annoncé par le serveur, sinon par la page,
/// sinon UTF-8.
fn decode(body: &[u8], content_type: Option<&str>) -> String {
    let announced = content_type.and_then(charset_in);
    let in_page = || {
        let start = &body[..body.len().min(CHARSET_WINDOW)];
        charset_in(&String::from_utf8_lossy(start))
    };
    let encoding = announced.or_else(in_page).unwrap_or(encoding_rs::UTF_8);
    encoding.decode(body).0.into_owned()
}

/// L'encodage nommé après `charset=`.
fn charset_in(text: &str) -> Option<&'static encoding_rs::Encoding> {
    let lower = text.to_ascii_lowercase();
    let rest = lower.split_once("charset=")?.1;
    let name = rest.trim_start_matches(['"', '\'', ' ']);
    let end = name
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':')))
        .unwrap_or(name.len());
    encoding_rs::Encoding::for_label(&name.as_bytes()[..end])
}

/// Retire de l'arbre ce qui n'est pas l'article : menus, commentaires, partage…
fn remove_surroundings(doc: &mut Html, title: &str) {
    let title = clean_text(title).to_lowercase();
    let found: Vec<NodeId> = doc
        .root_element()
        .descendants()
        .filter_map(ElementRef::wrap)
        .filter(|el| is_surrounding(*el, &title))
        .map(|el| el.id())
        .collect();
    for id in found {
        if let Some(mut node) = doc.tree.get_mut(id) {
            node.detach();
        }
    }
}

fn is_surrounding(el: ElementRef<'_>, title: &str) -> bool {
    let e = el.value();
    match e.name() {
        "nav" | "aside" | "footer" => return true,
        // Elles portent parfois des classes qui décrivent toute la page.
        "html" | "head" | "body" | "main" | "article" => return false,
        "h1" => {
            return crate::html::element_text(el, 4096)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
                == title;
        }
        _ => {}
    }
    e.attr("hidden").is_some()
        || e.attr("aria-hidden") == Some("true")
        || matches!(
            e.attr("role"),
            Some("navigation" | "complementary" | "contentinfo" | "banner" | "search")
        )
        || e.classes()
            .chain(e.id())
            .any(|name| SURROUNDINGS.contains(&name.to_ascii_lowercase().as_str()))
}

/// Longueur du texte suivi (hors liens) de chaque élément, en un parcours.
fn text_lengths(doc: &Html) -> HashMap<NodeId, usize> {
    let mut lengths = HashMap::new();
    let mut open: Vec<usize> = Vec::new();
    // Nombre d'éléments ouverts dont le texte ne compte pas.
    let mut ignored = 0_usize;
    let skips = |node: &HtmlNode| {
        node.as_element()
            .is_some_and(|e| e.name() == "a" || is_hidden(e.name()))
    };
    for edge in doc.root_element().traverse() {
        match edge {
            Edge::Open(node) => {
                open.push(0);
                ignored += usize::from(skips(node.value()));
                if ignored == 0
                    && let HtmlNode::Text(text) = node.value()
                {
                    let chars = text.split_whitespace().map(|w| w.chars().count() + 1).sum();
                    if chars >= MIN_RUN_CHARS
                        && let Some(last) = open.last_mut()
                    {
                        *last = chars;
                    }
                }
            }
            Edge::Close(node) => {
                ignored -= usize::from(skips(node.value()));
                let total = open.pop().unwrap_or(0);
                if let Some(parent) = open.last_mut() {
                    *parent += total;
                }
                if total > 0 && node.value().is_element() {
                    lengths.insert(node.id(), total);
                }
            }
        }
    }
    lengths
}

/// L'élément qui contient l'article : celui que la page désigne, s'il porte une
/// part notable du texte ; sinon le plus petit bloc qui en a l'essentiel.
fn find_article(doc: &Html) -> Option<ElementRef<'_>> {
    let lengths = text_lengths(doc);
    let length = |el: &ElementRef<'_>| lengths.get(&el.id()).copied().unwrap_or(0);
    let root = doc.root_element();
    let total = length(&root);
    if total == 0 {
        return None;
    }
    let elements = || root.descendants().filter_map(ElementRef::wrap);
    let named = [
        elements()
            .filter(|el| el.value().attr("itemprop") == Some("articleBody"))
            .max_by_key(length),
        elements()
            .filter(|el| el.value().name() == "article")
            .max_by_key(length),
    ];
    if let Some(el) = named
        .into_iter()
        .flatten()
        .find(|el| length(el) * 3 >= total)
    {
        return Some(el);
    }
    let mut at = root;
    while let Some(child) = at
        .children()
        .filter_map(ElementRef::wrap)
        .filter(|el| is_block(el.value().name()))
        .find(|el| length(el) * 10 >= total * 7)
    {
        at = child;
    }
    Some(at)
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "body"
            | "div"
            | "section"
            | "main"
            | "article"
            | "center"
            | "table"
            | "tbody"
            | "tr"
            | "td"
    )
}

/// Le contenu nettoyé, réécrit en HTML : adresses absolues, aucun autre attribut.
fn to_html(content: &Sanitized) -> String {
    let mut out = String::new();
    write_nodes(&mut out, &content.nodes, &content.images);
    out
}

fn write_nodes(out: &mut String, nodes: &[Node], images: &[Url]) {
    for node in nodes {
        if out.len() > MAX_CONTENT_BYTES {
            return;
        }
        match node {
            Node::Text { text } => escape(out, text),
            Node::Element { tag, children } => {
                out.extend(["<", tag, ">"]);
                if !matches!(*tag, "br" | "hr") {
                    write_nodes(out, children, images);
                    out.extend(["</", tag, ">"]);
                }
            }
            Node::Link { href, children, .. } => {
                out.push_str("<a href=\"");
                escape(out, href);
                out.push_str("\">");
                write_nodes(out, children, images);
                out.push_str("</a>");
            }
            Node::Image { index, alt } => {
                let Some(src) = images.get(*index) else {
                    continue;
                };
                out.push_str("<img src=\"");
                escape(out, src.as_str());
                out.push_str("\" alt=\"");
                escape(out, alt);
                out.push_str("\">");
            }
        }
    }
}

fn escape(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

#[cfg(test)]
#[path = "full_text_tests.rs"]
mod tests;
