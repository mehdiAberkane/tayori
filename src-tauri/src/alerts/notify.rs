//! Notifications des nouveaux articles : une seule par passage d'actualisation,
//! quel que soit le nombre d'articles.
//!
//! Un nouvel article est annoncé si sa source (ou sa catégorie) envoie des
//! notifications, ou s'il contient un mot-clé suivi qui en demande ; jamais
//! s'il contient un mot-clé masqué. Tout est coupé par défaut.
//!
//! Le texte vient des flux : il est réduit à une ligne de texte brut (sans
//! caractère de contrôle ni d'inversion de sens), puis tronqué.

use super::keywords::Matcher;

/// Longueur maximale du titre d'une notification (en caractères).
pub const MAX_TITLE_CHARS: usize = 64;
/// Longueur maximale d'un titre d'article dans le texte (en caractères).
pub const MAX_LINE_CHARS: usize = 100;
/// Nombre de titres d'articles cités quand il y en a plusieurs.
pub const LISTED_TITLES: usize = 3;

/// Un nouvel article, avec ce qu'il faut pour décider de l'annoncer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewItem {
    pub title: String,
    pub summary: Option<String>,
    pub source_title: String,
    /// La source, ou sa catégorie, envoie des notifications.
    pub source_notifies: bool,
}

/// Notification à montrer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
}

/// Caractères invisibles qui peuvent tromper la lecture (inversion de sens,
/// largeur nulle).
fn is_deceptive(c: char) -> bool {
    matches!(c,
        '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

/// Une ligne de texte sûre : sans contrôle ni caractère trompeur, espaces
/// regroupés, tronquée à `max` caractères (avec « … »).
pub fn safe_line(text: &str, max: usize) -> String {
    let cleaned: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .filter(|c| !is_deceptive(*c))
        .collect();
    let line = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max {
        return line;
    }
    let mut cut: String = line.chars().take(max.saturating_sub(1)).collect();
    cut = cut.trim_end().to_owned();
    cut.push('…');
    cut
}

fn title_or_default(title: &str) -> String {
    let line = safe_line(title, MAX_LINE_CHARS);
    if line.is_empty() {
        "(sans titre)".to_owned()
    } else {
        line
    }
}

/// La notification d'un passage, ou `None` s'il n'y a rien à annoncer.
pub fn plan(items: &[NewItem], matcher: &Matcher) -> Option<Notice> {
    let announced: Vec<(&NewItem, Vec<String>)> = items
        .iter()
        .filter_map(|item| {
            let marks = matcher.marks(&item.title, item.summary.as_deref());
            if marks.muted_by.is_some() || !(item.source_notifies || marks.notify) {
                return None;
            }
            let keywords = if marks.notify {
                marks.watched
            } else {
                Vec::new()
            };
            Some((item, keywords))
        })
        .collect();

    match announced.as_slice() {
        [] => None,
        [(item, keywords)] => {
            let title = match keywords.first() {
                Some(k) => format!("« {k} » · {}", item.source_title),
                None => item.source_title.clone(),
            };
            Some(Notice {
                title: safe_line(&title, MAX_TITLE_CHARS),
                body: title_or_default(&item.title),
            })
        }
        many => {
            let with_keyword = many.iter().filter(|(_, k)| !k.is_empty()).count();
            let mut title = format!("{} nouveaux articles", many.len());
            if with_keyword > 0 {
                title.push_str(&format!(" (mots-clés : {with_keyword})"));
            }
            let mut lines: Vec<String> = many
                .iter()
                .take(LISTED_TITLES)
                .map(|(item, _)| title_or_default(&item.title))
                .collect();
            let rest = many.len().saturating_sub(LISTED_TITLES);
            if rest > 0 {
                lines.push(format!(
                    "… et {rest} autre{}",
                    if rest > 1 { "s" } else { "" }
                ));
            }
            Some(Notice {
                title: safe_line(&title, MAX_TITLE_CHARS),
                body: lines.join("\n"),
            })
        }
    }
}
