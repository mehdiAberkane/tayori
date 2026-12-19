//! Articles écrits en Markdown, pour un fichier choisi par l'utilisateur.
//!
//! Titres, résumés et contenus viennent des flux : ils sont échappés pour rester
//! du texte, sans balise HTML ni mise en forme ajoutée. Les images deviennent de
//! simples liens : ouvrir le fichier ne doit rien charger sur le réseau.

mod content;
mod export;
mod highlights;

pub use content::render;
pub use export::{Clock, Selection, article_markdown, file_stem, selection_markdown};
pub use highlights::highlights_markdown;

use url::Url;

use crate::reader::link_target;

/// Caractères qui pourraient ouvrir une mise en forme, un lien ou du HTML.
const SPECIAL: &str = "\\`*_[]<>|~&$";

/// Texte d'un flux sur une seule ligne, sans rien que Markdown interprète.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    push_escaped(&mut out, text);
    out.trim().to_owned()
}

/// Ajoute du texte échappé ; les blancs qui se suivent n'en font qu'un.
fn push_escaped(out: &mut String, text: &str) {
    for c in text.chars() {
        if c.is_whitespace() {
            if !out.is_empty() && !out.ends_with([' ', '\n']) {
                out.push(' ');
            }
        } else if !is_invisible(c) {
            if SPECIAL.contains(c) {
                out.push('\\');
            }
            out.push(c);
        }
    }
}

/// Caractères de contrôle, et ceux qui changent le sens d'écriture : ils
/// feraient lire autre chose que ce qui est écrit.
fn is_invisible(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Un début de ligne ne doit ouvrir ni liste, ni titre, ni trait.
fn guard_line(line: &str) -> String {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &line[digits..];
    let at = match rest.chars().next() {
        Some('.' | ')') if digits > 0 => digits,
        Some('-' | '+' | '#' | '=') if digits == 0 => 0,
        _ => return line.to_owned(),
    };
    format!("{}\\{}", &line[..at], &line[at..])
}

/// Paragraphe dont chaque ligne reste du texte.
fn paragraph(text: &str) -> String {
    let lines: Vec<String> = text.trim().lines().map(guard_line).collect();
    lines.join("\n")
}

/// Adresse entre chevrons, qu'aucun de ses caractères ne peut refermer.
fn destination(url: &Url) -> String {
    let url = url
        .as_str()
        .replace('\\', "%5C")
        .replace('<', "%3C")
        .replace('>', "%3E");
    format!("<{url}>")
}

/// Adresse d'article à écrire : http(s) seulement, sans identifiants.
fn article_link(raw: Option<&str>) -> Option<String> {
    raw.and_then(|u| link_target(u, None))
        .map(|u| destination(&u))
}

#[cfg(test)]
mod tests;
