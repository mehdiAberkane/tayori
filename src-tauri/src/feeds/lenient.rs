//! Lecture d'un flux, un peu plus tolérante que `feed-rs`.
//!
//! `feed-rs` refuse tout un flux Atom dès qu'un de ses textes est vide
//! (`<summary></summary>`), ce que GitLab écrit partout. Ces éléments ne disent
//! rien : on les retire et on relit.

use feed_rs::model::Feed;
use feed_rs::parser::{self, ParseErrorKind, ParseFeedError};
use quick_xml::events::{BytesText, Event};
use quick_xml::{Reader, Writer};

/// Textes qu'un flux peut laisser vides.
const TEXTS: [&str; 6] = [
    "title",
    "subtitle",
    "rights",
    "summary",
    "content",
    "description",
];

pub(super) fn parse(body: &[u8]) -> Option<Feed> {
    match parser::parse(body) {
        Ok(feed) => Some(feed),
        Err(ParseFeedError::ParseError(ParseErrorKind::MissingContent { .. })) => {
            parser::parse(without_empty_texts(body)?.as_slice()).ok()
        }
        Err(_) => None,
    }
}

fn is_blank(text: &BytesText) -> bool {
    let text: &str = text.as_ref();
    text.trim().is_empty()
}

/// Le même XML sans ses textes vides ; `None` s'il est mal formé. Un `<content>`
/// qui a une adresse (`src`) n'est pas vide.
fn without_empty_texts(body: &[u8]) -> Option<Vec<u8>> {
    let mut reader = Reader::from_reader(body);
    let mut writer = Writer::new(Vec::with_capacity(body.len()));
    // Ouverture d'un texte, gardée tant qu'on n'a pas vu ce qu'il contient.
    let mut held: Vec<Event> = Vec::new();
    loop {
        let event = reader.read_event().ok()?;
        match &event {
            Event::Eof => break,
            Event::Text(text) if !held.is_empty() && is_blank(text) => {
                held.push(event);
                continue;
            }
            Event::End(_) if !held.is_empty() => {
                held.clear();
                continue;
            }
            _ => {}
        }
        for kept in held.drain(..) {
            writer.write_event(kept).ok()?;
        }
        let is_text = |e: &quick_xml::events::BytesStart| {
            TEXTS.contains(&e.local_name().as_ref())
                && !matches!(e.try_get_attribute("src"), Ok(Some(_)))
        };
        match event {
            Event::Start(ref e) if is_text(e) => held.push(event),
            Event::Empty(ref e) if is_text(e) => {}
            event => writer.write_event(event).ok()?,
        }
    }
    Some(writer.into_inner())
}
