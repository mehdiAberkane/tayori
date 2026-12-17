//! Lecture du HTML non fiable, à coût borné.
//!
//! L'analyseur HTML parcourt à chaque balise la pile des éléments ouverts, et à
//! chaque attribut ceux déjà lus : quelques mégaoctets de balises imbriquées
//! l'occuperaient pendant des heures. Deux façons de lire, donc :
//! - `visible_text` : le texte seul, en un parcours, sans construire d'arbre ;
//! - `parse_document` / `parse_fragment` : un arbre, quand il en faut un
//!   (sélecteurs, lecteur), avec une profondeur et une durée maximales. Au-delà,
//!   la lecture s'arrête et l'arbre contient ce qui a déjà été lu.

use std::time::{Duration, Instant};

use html5ever::driver::{self, Parser};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::{QualName, local_name, ns};
use scraper::{ElementRef, Html, HtmlTreeSink, Node};

/// Profondeur maximale d'un arbre (celle des navigateurs). Vérifiée entre deux
/// morceaux : l'arbre peut la dépasser de ce que contient un morceau.
pub const MAX_TREE_DEPTH: usize = 512;
/// Durée maximale d'une analyse : arrête ce que la profondeur ne voit pas
/// (balise aux attributs innombrables…). Une vraie page prend moins de 0,2 s.
const MAX_PARSE_TIME: Duration = Duration::from_secs(2);
/// Taille des morceaux donnés à l'analyseur, en octets.
const CHUNK_BYTES: usize = 4096;
/// Octets de HTML gardés par caractère voulu : une entité (`&hellip;`) est plus
/// longue que le caractère qu'elle donne.
const BYTES_PER_CHAR: usize = 32;

/// Éléments dont le contenu n'est pas du HTML : lu jusqu'à leur balise fermante.
const RAW_ELEMENTS: &[&str] = &[
    "script", "style", "noscript", "title", "textarea", "iframe", "xmp", "noembed", "noframes",
];

/// Éléments qui vont à la ligne : leur texte ne touche pas celui d'à côté.
const LINE_ELEMENTS: [&str; 26] = [
    "address",
    "article",
    "blockquote",
    "br",
    "dd",
    "div",
    "dt",
    "figcaption",
    "figure",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "li",
    "p",
    "pre",
    "section",
    "table",
    "td",
    "th",
    "tr",
];

/// Éléments dont le texte n'est pas affiché.
pub fn is_hidden(name: &str) -> bool {
    matches!(name, "script" | "style" | "noscript" | "template")
}

// --- Texte seul ---------------------------------------------------------------

/// Texte visible d'un fragment HTML : balises, commentaires, scripts et styles
/// retirés, entités décodées, espaces regroupés, `max_chars` caractères au plus.
pub fn visible_text(raw: &str, max_chars: usize) -> String {
    if !raw.contains('<') {
        return collapse(raw, max_chars);
    }
    let stripped = strip_markup(raw, max_chars.saturating_mul(BYTES_PER_CHAR));
    // Il ne reste aucune balise : l'analyseur ne sert qu'à décoder les entités.
    let text: String = Html::parse_fragment(&stripped)
        .root_element()
        .text()
        .collect();
    collapse(&text, max_chars)
}

/// Espaces regroupés, sans espace au début ni à la fin.
fn collapse(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut left = max_chars;
    for word in text.split_whitespace() {
        if !out.is_empty() {
            if left <= 1 {
                break;
            }
            out.push(' ');
            left -= 1;
        }
        for c in word.chars() {
            if left == 0 {
                return out;
            }
            out.push(c);
            left -= 1;
        }
    }
    out
}

/// Ajoute du texte : espaces regroupés, et `<` écrit en entité pour ne jamais
/// reformer une balise avec ce qui suit. S'arrête une fois `max_bytes` atteint.
fn push_text(out: &mut String, text: &str, max_bytes: usize) {
    for c in text.chars() {
        if out.len() >= max_bytes {
            break;
        }
        if c == '<' {
            out.push_str("&lt;");
        } else if !c.is_whitespace() {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
}

/// Retire les balises en un seul parcours : chaque octet est lu un nombre fixe
/// de fois, quelle que soit l'imbrication. S'arrête après `max_bytes` gardés.
fn strip_markup(raw: &str, max_bytes: usize) -> String {
    let mut out = String::new();
    let mut rest = raw;
    // Nombre de `<template>` ouverts : leur contenu n'est pas affiché.
    let mut templates = 0usize;
    while out.len() < max_bytes {
        let Some(open) = rest.find('<') else {
            if templates == 0 {
                push_text(&mut out, rest, max_bytes);
            }
            break;
        };
        if templates == 0 {
            push_text(&mut out, &rest[..open], max_bytes);
        }
        let markup = &rest[open + 1..];
        let closing = markup.starts_with('/');
        let tag = &markup[usize::from(closing)..];
        rest = if tag.starts_with(|c: char| c.is_ascii_alphabetic()) {
            let name_len = tag
                .find(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>'))
                .unwrap_or(tag.len());
            let name = &tag[..name_len];
            let after = after_tag(&tag[name_len..]);
            if name.eq_ignore_ascii_case("template") {
                templates = if closing {
                    templates.saturating_sub(1)
                } else {
                    templates + 1
                };
            }
            if templates == 0 && LINE_ELEMENTS.iter().any(|l| name.eq_ignore_ascii_case(l)) {
                push_text(&mut out, " ", max_bytes);
            }
            let raw_name = RAW_ELEMENTS.iter().find(|r| name.eq_ignore_ascii_case(r));
            match raw_name {
                Some(raw_name) if !closing => {
                    let end = raw_end(after, raw_name);
                    if templates == 0 && !is_hidden(raw_name) {
                        push_text(&mut out, &after[..end], max_bytes);
                    }
                    &after[end..]
                }
                _ => after,
            }
        } else if let Some(comment) = markup.strip_prefix("!--") {
            after_comment(comment)
        } else if closing || markup.starts_with(['!', '?']) {
            // Doctype, instruction, « </> » : ignorés jusqu'au prochain « > ».
            markup.find('>').map_or("", |end| &markup[end + 1..])
        } else {
            // Un « < » isolé est du texte.
            if templates == 0 {
                push_text(&mut out, "<", max_bytes);
            }
            markup
        };
    }
    out
}

/// Ce qui suit la fin d'une balise, dont on donne la partie après le nom. Un
/// « > » dans une valeur entre guillemets ne la termine pas.
fn after_tag(mut attrs: &str) -> &str {
    while let Some(at) = attrs.find(['=', '>']) {
        if attrs.as_bytes()[at] == b'>' {
            return &attrs[at + 1..];
        }
        attrs = attrs[at + 1..].trim_ascii_start();
        if let Some(quote) = attrs.chars().next().filter(|c| matches!(c, '"' | '\'')) {
            let Some(end) = attrs[1..].find(quote) else {
                return "";
            };
            attrs = &attrs[end + 2..];
        }
    }
    ""
}

/// Ce qui suit un commentaire, dont on donne la partie après `<!--`.
fn after_comment(comment: &str) -> &str {
    if let Some(rest) = comment
        .strip_prefix('>')
        .or_else(|| comment.strip_prefix("->"))
    {
        return rest;
    }
    comment.find("-->").map_or("", |end| &comment[end + 3..])
}

/// Position de la balise fermante `</name`, ou la fin du texte.
fn raw_end(text: &str, name: &str) -> usize {
    let bytes = text.as_bytes();
    text.match_indices("</")
        .map(|(at, _)| at)
        .find(|at| {
            let start = at + 2;
            let end = start + name.len();
            bytes
                .get(start..end)
                .is_some_and(|found| found.eq_ignore_ascii_case(name.as_bytes()))
                && bytes
                    .get(end)
                    .is_none_or(|b| b.is_ascii_whitespace() || matches!(b, b'/' | b'>'))
        })
        .unwrap_or(text.len())
}

// --- Arbre --------------------------------------------------------------------

/// Arbre d'une page, à profondeur et durée bornées.
pub fn parse_document(html: &str) -> Html {
    let sink = HtmlTreeSink::new(Html::new_document());
    feed(
        driver::parse_document(sink, Default::default()),
        html,
        MAX_PARSE_TIME,
    )
}

/// Arbre d'un fragment (contenu d'article), à profondeur et durée bornées.
pub fn parse_fragment(html: &str) -> Html {
    let sink = HtmlTreeSink::new(Html::new_fragment());
    let body = QualName::new(None, ns!(html), local_name!("body"));
    feed(
        driver::parse_fragment(sink, Default::default(), body, Vec::new(), false),
        html,
        MAX_PARSE_TIME,
    )
}

fn feed(mut parser: Parser<HtmlTreeSink>, html: &str, max_time: Duration) -> Html {
    let start = Instant::now();
    let mut rest = html;
    let mut seen = 0;
    while !rest.is_empty() {
        let (chunk, next) = rest.split_at(rest.floor_char_boundary(CHUNK_BYTES));
        rest = next;
        parser.process(StrTendril::from_slice(chunk));
        let too_deep = {
            let html = parser.tokenizer.sink.sink.0.borrow();
            let nodes = html.tree.nodes();
            let new = nodes.len() - seen;
            seen = nodes.len();
            nodes
                .rev()
                .take(new)
                .any(|node| node.ancestors().nth(MAX_TREE_DEPTH).is_some())
        };
        if too_deep || start.elapsed() > max_time {
            break;
        }
    }
    parser.finish()
}

/// Texte visible d'un élément d'un arbre, en un parcours. `max_bytes` : la
/// lecture s'arrête une fois cette taille atteinte.
pub fn element_text(el: ElementRef<'_>, max_bytes: usize) -> String {
    let hidden = |node: &Node| node.as_element().is_some_and(|e| is_hidden(e.name()));
    let mut out = String::new();
    if el.ancestors().any(|a| hidden(a.value())) {
        return out;
    }
    let mut next = Some(*el);
    while let Some(node) = next {
        if out.len() >= max_bytes {
            break;
        }
        if let Some(text) = node.value().as_text() {
            out.push_str(text);
        }
        // Descendre, sauf dans un élément caché ; sinon passer au voisin, ou à
        // celui du premier parent qui en a un, sans sortir de `el`.
        let child = (!hidden(node.value()))
            .then(|| node.first_child())
            .flatten();
        next = child.or_else(|| {
            let mut at = node;
            loop {
                if at.id() == el.id() {
                    return None;
                }
                if let Some(sibling) = at.next_sibling() {
                    return Some(sibling);
                }
                at = at.parent()?;
            }
        });
    }
    out
}

#[cfg(test)]
mod tests;
