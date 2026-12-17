//! Types de sources. Chacun transforme ce qui a été téléchargé en articles,
//! derrière la même interface (`SourceKind::articles`) : en ajouter un ne
//! touche ni à l'actualisation ni à la base.
//!
//! - `Feed` : flux RSS, Atom ou JSON Feed (y compris celui d'une chaîne
//!   YouTube, d'un compte Mastodon ou Bluesky, ou d'un dépôt, dont l'adresse est
//!   trouvée par `youtube`, `social` et `forge`).
//! - `Page` : page web suivie avec un sélecteur CSS (`page`).
//! - `Vuln` : base de vulnérabilités, reconnue à son adresse (`vulns`).

pub mod forge;
pub mod page;
pub mod social;
pub mod vulns;
pub mod youtube;

use url::Url;

use crate::db::NewArticle;
use crate::feeds::{self, MAX_FEED_BYTES, MAX_PAGE_BYTES};
use crate::refresh::schedule::MIN_INTERVAL_MINUTES;
use vulns::VulnFeed;

/// Intervalle minimal d'actualisation d'une page suivie, en minutes : une
/// page entière coûte plus cher qu'un flux au site qui la sert.
pub const PAGE_MIN_INTERVAL_MINUTES: u32 = 180;

/// Nom des types dans la base.
pub const FEED: &str = "feed";
pub const PAGE: &str = "page";
/// Nom donné à la fenêtre pour une base de vulnérabilités (un flux, dans la base).
pub const VULN: &str = "vuln";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceKind {
    Feed,
    Page { selector: String },
    Vuln(VulnFeed),
}

impl SourceKind {
    /// Type d'une source tel qu'enregistré dans la base.
    pub fn from_db(kind: &str, selector: Option<&str>, feed_url: &str) -> Result<Self, String> {
        match (kind, selector) {
            (FEED, _) => Ok(Url::parse(feed_url)
                .ok()
                .and_then(|url| VulnFeed::from_url(&url))
                .map_or(SourceKind::Feed, SourceKind::Vuln)),
            (PAGE, Some(selector)) => Ok(SourceKind::Page {
                selector: selector.to_owned(),
            }),
            (PAGE, None) => Err("page suivie sans sélecteur".to_owned()),
            _ => Err(format!("type de source inconnu : {kind}")),
        }
    }

    /// Taille maximale de ce qui est téléchargé pour ce type.
    pub fn max_bytes(&self) -> usize {
        match self {
            SourceKind::Feed | SourceKind::Vuln(_) => MAX_FEED_BYTES,
            SourceKind::Page { .. } => MAX_PAGE_BYTES,
        }
    }

    /// Intervalle minimal d'actualisation, en minutes.
    pub fn min_interval_minutes(&self) -> u32 {
        match self {
            SourceKind::Feed => MIN_INTERVAL_MINUTES,
            SourceKind::Page { .. } => PAGE_MIN_INTERVAL_MINUTES,
            SourceKind::Vuln(feed) => feed.min_interval_minutes(),
        }
    }

    /// Adresse à demander à ce passage.
    pub fn request_url(&self, stored: &Url, now: i64) -> Url {
        match self {
            SourceKind::Vuln(feed) => feed.request_url(stored, now),
            SourceKind::Feed | SourceKind::Page { .. } => stored.clone(),
        }
    }

    /// Articles tirés de ce qui a été téléchargé.
    pub fn articles(&self, body: &[u8], url: &Url, now: i64) -> Result<Vec<NewArticle>, String> {
        match self {
            SourceKind::Feed => feeds::parse_articles(body, url).map_err(|e| e.to_string()),
            SourceKind::Page { selector } => {
                page::parse_articles(body, url, selector).map_err(|e| e.to_string())
            }
            SourceKind::Vuln(feed) => feed.articles(body, now),
        }
    }
}

#[cfg(test)]
mod tests;
