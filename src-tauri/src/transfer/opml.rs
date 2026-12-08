//! OPML : lecture (import) et écriture (export) des abonnements.
//!
//! Le fichier vient de l'extérieur : taille plafonnée, profondeur et nombre de
//! lignes bornés, et aucune entité XML n'est jamais résolue (quick-xml ne lit
//! pas de DTD) ; un fichier qui déclare des entités est refusé.

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

/// Taille maximale d'un fichier OPML.
pub const MAX_OPML_BYTES: usize = 5 * 1024 * 1024;
/// Nombre maximal de sources lues dans un fichier.
pub const MAX_OPML_FEEDS: usize = 5_000;
const MAX_DEPTH: usize = 32;

/// Source lue dans un OPML, avant toute validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpmlFeed {
    pub feed_url: String,
    pub title: String,
    pub site_url: Option<String>,
    /// Dossier le plus proche qui contient la source.
    pub category: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpmlError {
    TooLarge,
    TooMany,
    TooDeep,
    Entities,
    NotOpml,
    Malformed(String),
}

impl std::fmt::Display for OpmlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpmlError::TooLarge => write!(
                f,
                "fichier trop gros (plus de {} Mio)",
                MAX_OPML_BYTES / 1024 / 1024
            ),
            OpmlError::TooMany => write!(f, "plus de {MAX_OPML_FEEDS} sources dans le fichier"),
            OpmlError::TooDeep => write!(f, "dossiers imbriqués trop profondément"),
            OpmlError::Entities => write!(f, "fichier refusé : il déclare des entités XML"),
            OpmlError::NotOpml => write!(f, "ce fichier n'est pas un OPML"),
            OpmlError::Malformed(e) => write!(f, "fichier OPML illisible : {e}"),
        }
    }
}

fn attrs(e: &BytesStart<'_>) -> Result<Vec<(String, String)>, OpmlError> {
    let mut out = Vec::new();
    for attr in e.attributes() {
        let attr = attr.map_err(|err| OpmlError::Malformed(err.to_string()))?;
        let key = attr.key.as_ref().to_ascii_lowercase();
        let value = attr
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_err(|err| OpmlError::Malformed(err.to_string()))?;
        out.push((key, value.into_owned()));
    }
    Ok(out)
}

fn get<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.trim())
        .filter(|v| !v.is_empty())
}

/// Lit les sources d'un fichier OPML.
pub fn parse_opml(bytes: &[u8]) -> Result<Vec<OpmlFeed>, OpmlError> {
    if bytes.len() > MAX_OPML_BYTES {
        return Err(OpmlError::TooLarge);
    }
    let mut reader = Reader::from_reader(bytes);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut feeds = Vec::new();
    // Pour chaque <outline> ouvert : le nom du dossier, s'il en est un.
    let mut stack: Vec<Option<String>> = Vec::new();
    let mut seen_root = false;

    loop {
        let event = reader
            .read_event_into(&mut buf)
            .map_err(|e| OpmlError::Malformed(e.to_string()))?;
        match event {
            Event::DocType(d) => {
                if d.as_ref().to_ascii_uppercase().contains("ENTITY") {
                    return Err(OpmlError::Entities);
                }
            }
            Event::Start(ref e) | Event::Empty(ref e) => {
                let empty = matches!(event, Event::Empty(_));
                let name = e.local_name();
                let name = name.as_ref().to_ascii_lowercase();
                if name == "opml" {
                    seen_root = true;
                    continue;
                }
                if name != "outline" {
                    continue;
                }
                let a = attrs(e)?;
                let title = get(&a, "title").or_else(|| get(&a, "text"));
                if let Some(url) = get(&a, "xmlurl") {
                    if feeds.len() >= MAX_OPML_FEEDS {
                        return Err(OpmlError::TooMany);
                    }
                    let category = stack.iter().rev().find_map(Clone::clone);
                    feeds.push(OpmlFeed {
                        feed_url: url.to_owned(),
                        title: title.unwrap_or_default().to_owned(),
                        site_url: get(&a, "htmlurl").map(str::to_owned),
                        category,
                    });
                    if !empty {
                        stack.push(None);
                    }
                } else if !empty {
                    stack.push(title.map(str::to_owned));
                }
                if stack.len() > MAX_DEPTH {
                    return Err(OpmlError::TooDeep);
                }
            }
            Event::End(ref e) => {
                if e.local_name().as_ref().eq_ignore_ascii_case("outline") {
                    stack.pop();
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    if !seen_root {
        return Err(OpmlError::NotOpml);
    }
    Ok(feeds)
}

/// Échappe un texte pour un attribut XML.
fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // Caractères de contrôle interdits en XML 1.0 : retirés.
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

/// Source à écrire dans un OPML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportFeed<'a> {
    pub feed_url: &'a str,
    pub title: &'a str,
    pub site_url: Option<&'a str>,
}

/// Écrit un OPML : un dossier par catégorie, puis les sources sans catégorie.
pub fn write_opml(groups: &[(&str, Vec<ExportFeed<'_>>)], loose: &[ExportFeed<'_>]) -> String {
    let feed_line = |indent: &str, f: &ExportFeed<'_>| {
        let site = f
            .site_url
            .map(|s| format!(" htmlUrl=\"{}\"", escape(s)))
            .unwrap_or_default();
        format!(
            "{indent}<outline type=\"rss\" text=\"{t}\" title=\"{t}\" xmlUrl=\"{u}\"{site}/>\n",
            t = escape(f.title),
            u = escape(f.feed_url),
        )
    };
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n  <head>\n    <title>Abonnements Tayori</title>\n  </head>\n  <body>\n",
    );
    for (name, feeds) in groups {
        out.push_str(&format!(
            "    <outline text=\"{n}\" title=\"{n}\">\n",
            n = escape(name)
        ));
        for f in feeds {
            out.push_str(&feed_line("      ", f));
        }
        out.push_str("    </outline>\n");
    }
    for f in loose {
        out.push_str(&feed_line("    ", f));
    }
    out.push_str("  </body>\n</opml>\n");
    out
}
