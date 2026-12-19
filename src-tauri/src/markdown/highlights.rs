//! Surlignages et notes en Markdown (TAY-69). Les passages viennent d'un flux
//! et les notes de l'utilisateur : tout est échappé, sur une seule ligne.

use std::collections::{HashMap, HashSet};

use super::export::Clock;
use super::{article_link, escape};
use crate::db::{Highlight, HighlightEntry, Source};

/// Un passage en citation, puis sa note.
fn push_highlight(parts: &mut Vec<String>, highlight: &Highlight) {
    let quote = escape(&highlight.quote);
    if quote.is_empty() {
        return;
    }
    parts.push(format!("> {quote}"));
    let note = escape(&highlight.note);
    if !note.is_empty() {
        parts.push(format!("Note : {note}"));
    }
}

/// Section ajoutée à l'export d'un article ; rien s'il n'a aucun surlignage.
pub fn article_highlights(highlights: &[Highlight]) -> Vec<String> {
    let mut parts = Vec::new();
    for highlight in highlights {
        push_highlight(&mut parts, highlight);
    }
    if !parts.is_empty() {
        parts.splice(0..0, ["---".to_owned(), "## Mes surlignages".to_owned()]);
    }
    parts
}

/// Tous les surlignages, par article, dans l'ordre reçu (les plus récents d'abord).
pub fn highlights_markdown(entries: &[HighlightEntry], sources: &[Source], clock: Clock) -> String {
    let names: HashMap<i64, &str> = sources.iter().map(|s| (s.id, s.title.as_str())).collect();
    let mut head = vec![format!(
        "{} surlignage{}",
        entries.len(),
        if entries.len() > 1 { "s" } else { "" }
    )];
    head.extend(clock.long(clock.now).map(|d| format!("exporté le {d}")));
    let mut parts = vec!["# Mes surlignages".to_owned(), head.join(" · ")];
    let mut done = HashSet::new();
    for entry in entries {
        let article = entry.highlight.article_id;
        if !done.insert(article) {
            continue;
        }
        let title = match escape(&entry.article_title) {
            t if t.is_empty() => "(sans titre)".to_owned(),
            t => t,
        };
        parts.push(match article_link(entry.article_url.as_deref()) {
            Some(link) => format!("## [{title}]({link})"),
            None => format!("## {title}"),
        });
        if let Some(source) = names.get(&entry.source_id).map(|s| escape(s))
            && !source.is_empty()
        {
            parts.push(source);
        }
        for same in entries.iter().filter(|e| e.highlight.article_id == article) {
            push_highlight(&mut parts, &same.highlight);
        }
    }
    let mut text = parts.join("\n\n");
    text.push('\n');
    text
}
