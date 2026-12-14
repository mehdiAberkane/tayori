//! Lecture des réponses et écriture du contenu des articles.

use jiff::Timestamp;
use serde::Deserialize;

use crate::feeds::MAX_CONTENT_BYTES;

const MAX_REFERENCES: usize = 20;

pub(super) const UNREADABLE: &str =
    "la réponse de la source est illisible : son format a peut-être changé";

pub(super) fn read<'a, T: Deserialize<'a>>(body: &'a [u8]) -> Result<T, String> {
    serde_json::from_slice(body).map_err(|_| UNREADABLE.to_owned())
}

/// Date ISO en secondes Unix ; sans fuseau, elle est en UTC.
pub(super) fn date(raw: &str) -> Option<i64> {
    let full = match raw.len() {
        10 => format!("{raw}T00:00:00Z"),
        _ if raw.ends_with('Z') => raw.to_owned(),
        _ => format!("{raw}Z"),
    };
    full.parse::<Timestamp>().ok().map(|t| t.as_second())
}

pub(super) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Espaces regroupés, coupé à `max` caractères. Ces textes ne sont pas du HTML :
/// un `<script>` cité dans un avis est à garder tel quel.
pub(super) fn plain(text: &str, max: usize) -> String {
    let mut out = String::new();
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
        if out.len() > max * 4 {
            break;
        }
    }
    out.chars().take(max).collect()
}

/// Contenu d'article en HTML, écrit morceau par morceau dans une limite de taille.
#[derive(Default)]
pub(super) struct Content(pub(super) String);

impl Content {
    pub(super) fn push(&mut self, html: &str) {
        if self.0.len() + html.len() <= MAX_CONTENT_BYTES {
            self.0.push_str(html);
        }
    }

    /// Un paragraphe par bloc de texte séparé par une ligne vide.
    pub(super) fn paragraphs(&mut self, text: &str) {
        for block in text.replace("\r\n", "\n").split("\n\n") {
            if !block.trim().is_empty() {
                self.push(&format!("<p>{}</p>", escape(block.trim())));
            }
        }
    }

    pub(super) fn list(&mut self, title: &str, items: impl Iterator<Item = String>) {
        let items: String = items.map(|i| format!("<li>{i}</li>")).collect();
        if !items.is_empty() {
            self.push(&format!("<p>{title}</p><ul>{items}</ul>"));
        }
    }

    pub(super) fn references<'a>(&mut self, urls: impl Iterator<Item = &'a str>) {
        let links = urls
            .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
            .take(MAX_REFERENCES)
            .map(|u| format!("<a href=\"{0}\">{0}</a>", escape(u)));
        self.list("Références", links);
    }
}

pub(super) fn score(value: Option<f64>, max: f64) -> Option<f64> {
    value.filter(|v| v.is_finite() && *v > 0.0 && *v <= max)
}
