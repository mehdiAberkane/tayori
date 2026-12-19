//! Les deux fichiers exportés : un article entier, ou une liste d'articles.

use std::collections::HashMap;

use jiff::Timestamp;

use super::{article_link, escape, paragraph, render};
use crate::alerts::keywords::fold;
use crate::db::{Article, Category, Highlight, Source};
use crate::kinds::vulns::Severity;
use crate::reader::Sanitized;

const MONTHS: [&str; 12] = [
    "janvier",
    "février",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "août",
    "septembre",
    "octobre",
    "novembre",
    "décembre",
];
/// Longueur maximale du nom de fichier proposé, sans son extension.
const MAX_STEM_CHARS: usize = 60;
/// Décalage horaire le plus grand qui existe, en minutes.
const MAX_OFFSET_MINUTES: i32 = 14 * 60;

/// L'heure, et le décalage horaire de la fenêtre pour dater comme à l'écran.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    pub now: i64,
    offset_minutes: i32,
}

impl Clock {
    pub fn new(now: i64, offset_minutes: i32) -> Self {
        Self {
            now,
            offset_minutes: offset_minutes.clamp(-MAX_OFFSET_MINUTES, MAX_OFFSET_MINUTES),
        }
    }

    fn date(self, at: i64) -> Option<jiff::civil::Date> {
        let local = at.checked_add(i64::from(self.offset_minutes) * 60)?;
        let local = Timestamp::from_second(local).ok()?;
        Some(jiff::tz::Offset::UTC.to_datetime(local).date())
    }

    /// « 17 décembre 2026 », ou rien si la date n'a pas de sens.
    pub(super) fn long(self, at: i64) -> Option<String> {
        let date = self.date(at)?;
        let month = MONTHS.get(usize::try_from(date.month()).ok()?.checked_sub(1)?)?;
        let day = match date.day() {
            1 => "1er".to_owned(),
            d => d.to_string(),
        };
        Some(format!("{day} {month} {}", date.year()))
    }

    /// Date du jour, pour un nom de fichier : « 2026-12-17 ».
    pub fn today(self) -> String {
        self.date(self.now)
            .map(|d| d.to_string())
            .unwrap_or_default()
    }
}

/// Une liste d'articles à exporter, avec de quoi nommer leurs sources.
pub struct Selection<'a> {
    pub title: &'a str,
    /// Recherche en cours, rappelée en tête du fichier.
    pub search: Option<&'a str>,
    pub articles: &'a [Article],
    pub sources: &'a [Source],
    pub categories: &'a [Category],
    /// Titres de catégories ; inutiles pour une seule source ou catégorie.
    pub by_category: bool,
    /// Il y avait plus d'articles que la limite.
    pub truncated: bool,
}

fn title_of(article: &Article) -> String {
    let title = escape(&article.title);
    if title.is_empty() {
        "(sans titre)".to_owned()
    } else {
        title
    }
}

/// Source, auteur, date, nombre de sources.
fn byline(article: &Article, source: Option<&str>, clock: Clock) -> String {
    let parts = [
        source.map(escape),
        article.author.as_deref().map(escape),
        clock.long(article.published_at.unwrap_or(article.received_at)),
        (article.sources > 1).then(|| format!("{} sources en parlent", article.sources)),
    ];
    let parts: Vec<String> = parts
        .into_iter()
        .flatten()
        .filter(|p| !p.is_empty())
        .collect();
    paragraph(&parts.join(" · "))
}

/// Ce qu'on sait de la faille, s'il y en a une.
fn vulnerability(article: &Article) -> Option<String> {
    let severity = article.severity.map(|s| match s {
        Severity::Low => "Sévérité faible",
        Severity::Medium => "Sévérité moyenne",
        Severity::High => "Sévérité élevée",
        Severity::Critical => "Sévérité critique",
    });
    let products: Vec<String> = article.products.iter().map(|p| escape(p)).collect();
    let parts: Vec<String> = [
        article.exploited.then(|| "Faille exploitée".to_owned()),
        severity.map(str::to_owned),
        article
            .cvss
            .map(|score| format!("CVSS {score:.1}").replace('.', ",")),
        article
            .epss
            .map(|p| format!("EPSS {:.1} %", p * 100.0).replace('.', ",")),
        (!products.is_empty()).then(|| format!("Produits : {}", products.join(", "))),
        (!products.is_empty()).then(|| {
            match article.triage {
                None => "À traiter",
                Some(crate::db::Triage::Fixed) => "Corrigé",
                Some(crate::db::Triage::NotAffected) => "Non concerné",
            }
            .to_owned()
        }),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| format!("**{}**", parts.join(" · ")))
}

fn summary(article: &Article) -> Option<String> {
    let text = paragraph(&escape(article.summary.as_deref()?));
    (!text.is_empty()).then_some(text)
}

fn finish(parts: &[String]) -> String {
    let mut text = parts.join("\n\n");
    text.push('\n');
    text
}

/// Un article et son contenu entier.
pub fn article_markdown(
    article: &Article,
    source: Option<&str>,
    content: &Sanitized,
    highlights: &[Highlight],
    clock: Clock,
) -> String {
    let mut parts = vec![format!("# {}", title_of(article))];
    let byline = byline(article, source, clock);
    if !byline.is_empty() {
        parts.push(byline);
    }
    if let Some(link) = article_link(article.url.as_deref()) {
        parts.push(format!("Article d'origine : {link}"));
    }
    parts.extend(vulnerability(article));
    parts.push("---".to_owned());
    let body = render(content);
    if body.is_empty() {
        parts.push(
            summary(article)
                .unwrap_or_else(|| "Le flux ne donne pas le contenu de cet article.".to_owned()),
        );
    } else {
        parts.push(body);
    }
    parts.extend(super::highlights::article_highlights(highlights));
    finish(&parts)
}

/// Plusieurs articles : titre, lien, source, date et résumé, par catégorie.
pub fn selection_markdown(selection: &Selection, clock: Clock) -> String {
    let count = selection.articles.len();
    let mut head = vec![format!(
        "{count} article{}",
        if count > 1 { "s" } else { "" }
    )];
    head.extend(clock.long(clock.now).map(|d| format!("exporté le {d}")));
    if let Some(search) = selection.search {
        head.push(format!("recherche « {} »", escape(search)));
    }
    let mut parts = vec![
        format!("# {}", escape(selection.title)),
        paragraph(&head.join(" · ")),
    ];
    if selection.truncated {
        parts.push(format!(
            "Seuls les {count} articles les plus récents sont dans ce fichier."
        ));
    }
    let sources: HashMap<i64, &Source> = selection.sources.iter().map(|s| (s.id, s)).collect();
    let category_of = |a: &Article| sources.get(&a.source_id).and_then(|s| s.category_id);
    let level = if selection.by_category { "###" } else { "##" };
    let entry = |parts: &mut Vec<String>, article: &Article| {
        let title = title_of(article);
        parts.push(match article_link(article.url.as_deref()) {
            Some(link) => format!("{level} [{title}]({link})"),
            None => format!("{level} {title}"),
        });
        let source = sources.get(&article.source_id).map(|s| s.title.as_str());
        let byline = byline(article, source, clock);
        if !byline.is_empty() {
            parts.push(byline);
        }
        parts.extend(vulnerability(article));
        parts.extend(summary(article));
    };
    if selection.by_category {
        let named = selection
            .categories
            .iter()
            .map(|c| (Some(c.id), c.name.as_str()));
        for (id, name) in named.chain([(None, "Sans catégorie")]) {
            let mut articles = selection
                .articles
                .iter()
                .filter(|a| category_of(a) == id)
                .peekable();
            if articles.peek().is_some() {
                parts.push(format!("## {}", escape(name)));
                articles.for_each(|a| entry(&mut parts, a));
            }
        }
    } else {
        selection.articles.iter().for_each(|a| entry(&mut parts, a));
    }
    finish(&parts)
}

/// Nom de fichier tiré d'un titre de flux : lettres, chiffres et tirets
/// seulement. Le préfixe écarte les noms réservés par Windows (`con`, `nul`…).
pub fn file_stem(title: &str) -> String {
    let mut stem = String::from("tayori");
    let folded = fold(title);
    for word in folded
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        if stem.len() + 1 + word.len() > MAX_STEM_CHARS {
            break;
        }
        stem.push('-');
        stem.push_str(word);
    }
    stem
}
