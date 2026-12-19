//! Veille de vulnérabilités : catalogue KEV de la CISA (failles exploitées),
//! avis de sécurité de GitHub et base NVD. Le CERT-FR publie un flux RSS
//! ordinaire : il n'a besoin ici que de son adresse.
//!
//! Aucun type à part dans la base : l'adresse enregistrée dit tout, et seule une
//! adresse construite ici (`VulnFeed::url`) est reconnue par `from_url`. Une
//! sauvegarde ou une saisie ne peut donc pas en fabriquer une autre.
//!
//! Ces réponses sont aussi peu fiables qu'un flux : textes bornés, contenu écrit
//! avec `<` et `&` échappés puis nettoyé à l'affichage comme celui d'un article.

mod cve;
mod github;
mod kev;
mod nvd;
mod text;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::db::NewArticle;
use crate::feeds::MAX_ENTRIES_PER_FEED;

pub use cve::{MAX_CVES_PER_ARTICLE, cited_cves, cve_id};
pub use kev::exploited_cves;

pub const KEV_URL: &str =
    "https://www.cisa.gov/sites/default/files/feeds/known_exploited_vulnerabilities.json";
const GITHUB_URL: &str = "https://api.github.com/advisories";
const NVD_URL: &str = "https://services.nvd.nist.gov/rest/json/cves/2.0";
pub const CERTFR_AVIS_URL: &str = "https://cert.cyber.gouv.fr/avis/feed/";
pub const CERTFR_ALERTES_URL: &str = "https://cert.cyber.gouv.fr/alerte/feed/";

/// Écosystèmes de GitHub proposés, avec leur nom affiché.
pub const ECOSYSTEMS: &[(&str, &str)] = &[
    ("npm", "npm"),
    ("pip", "Python (pip)"),
    ("go", "Go"),
    ("rust", "Rust"),
    ("composer", "PHP (Composer)"),
    ("maven", "Java (Maven)"),
    ("nuget", ".NET (NuGet)"),
    ("rubygems", "Ruby"),
    ("actions", "GitHub Actions"),
];

const DAY_SECS: i64 = 86_400;
const MAX_KEYWORD_CHARS: usize = 60;

/// De la plus basse à la plus haute : l'ordre sert à les comparer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Low,
    Medium,
    High,
    Critical,
}

impl Severity {
    /// Niveau écrit par une source ou dans la base ; `None` s'il est inconnu.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "low" => Some(Self::Low),
            "medium" | "moderate" => Some(Self::Medium),
            "high" => Some(Self::High),
            "critical" => Some(Self::Critical),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Critical => "critical",
        }
    }
}

/// Ce qu'une source de vulnérabilités sait d'un article.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Advisory {
    pub severity: Option<Severity>,
    /// Score CVSS, de 0 à 10.
    pub cvss: Option<f64>,
    /// Probabilité d'exploitation sous 30 jours (EPSS), de 0 à 1.
    pub epss: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VulnFeed {
    Kev,
    Github { ecosystem: &'static str },
    Nvd { keyword: String },
}

/// Source choisie dans la fenêtre.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Provider {
    Kev,
    Github { ecosystem: String },
    Nvd { keyword: String },
    CertfrAvis,
    CertfrAlertes,
}

/// Mot-clé pour la NVD : des mots simples, espaces regroupés.
pub fn validate_keyword(raw: &str) -> Result<String, String> {
    let keyword = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = keyword.chars().count();
    if count < 2 {
        return Err("donnez un mot-clé, par exemple le nom d'un logiciel".to_owned());
    }
    if count > MAX_KEYWORD_CHARS {
        return Err("mot-clé trop long".to_owned());
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '.' | '_' | '+');
    if !keyword.chars().all(plain) {
        return Err(
            "mot-clé refusé : lettres sans accent, chiffres, espaces, « - », « . », « _ » et « + »"
                .to_owned(),
        );
    }
    Ok(keyword)
}

impl Provider {
    /// Adresse à suivre, nom et site de la source.
    pub fn source(&self) -> Result<(String, String, &'static str), String> {
        let (feed, title, site) = match self {
            Self::CertfrAvis => {
                return Ok((
                    CERTFR_AVIS_URL.to_owned(),
                    "CERT-FR : avis".to_owned(),
                    "https://cert.cyber.gouv.fr/",
                ));
            }
            Self::CertfrAlertes => {
                return Ok((
                    CERTFR_ALERTES_URL.to_owned(),
                    "CERT-FR : alertes".to_owned(),
                    "https://cert.cyber.gouv.fr/",
                ));
            }
            Self::Kev => (
                VulnFeed::Kev,
                "CISA KEV : failles exploitées".to_owned(),
                "https://www.cisa.gov/known-exploited-vulnerabilities-catalog",
            ),
            Self::Github { ecosystem } => {
                let (id, name) = ECOSYSTEMS
                    .iter()
                    .find(|(id, _)| id == ecosystem)
                    .ok_or_else(|| "écosystème inconnu".to_owned())?;
                (
                    VulnFeed::Github { ecosystem: id },
                    format!("Avis GitHub : {name}"),
                    "https://github.com/advisories",
                )
            }
            Self::Nvd { keyword } => {
                let keyword = validate_keyword(keyword)?;
                let title = format!("NVD : {keyword}");
                (
                    VulnFeed::Nvd { keyword },
                    title,
                    "https://nvd.nist.gov/vuln/search",
                )
            }
        };
        let url = feed.url().ok_or_else(|| "adresse invalide".to_owned())?;
        Ok((url.into(), title, site))
    }
}

/// Faut-il tenir à jour la liste des failles exploitées pour cette source ?
pub fn is_watched(feed_url: &str) -> bool {
    matches!(feed_url, CERTFR_AVIS_URL | CERTFR_ALERTES_URL)
        || Url::parse(feed_url).is_ok_and(|u| VulnFeed::from_url(&u).is_some())
}

impl VulnFeed {
    /// Adresse enregistrée sur la source.
    pub fn url(&self) -> Option<Url> {
        match self {
            Self::Kev => Url::parse(KEV_URL),
            Self::Github { ecosystem } => Url::parse_with_params(
                GITHUB_URL,
                [
                    ("type", "reviewed"),
                    ("ecosystem", ecosystem),
                    ("sort", "published"),
                    ("per_page", "100"),
                ],
            ),
            Self::Nvd { keyword } => Url::parse_with_params(NVD_URL, [("keywordSearch", keyword)]),
        }
        .ok()
    }

    /// Reconnaît une adresse construite par `url`, et aucune autre.
    pub fn from_url(url: &Url) -> Option<Self> {
        let param = |name| {
            url.query_pairs()
                .find_map(|(k, v)| (k == name).then(|| v.into_owned()))
        };
        let feed = if url.as_str() == KEV_URL {
            Self::Kev
        } else if url.as_str().starts_with(GITHUB_URL) {
            let wanted = param("ecosystem")?;
            let (ecosystem, _) = ECOSYSTEMS.iter().find(|(id, _)| *id == wanted)?;
            Self::Github { ecosystem }
        } else if url.as_str().starts_with(NVD_URL) {
            Self::Nvd {
                keyword: validate_keyword(&param("keywordSearch")?).ok()?,
            }
        } else {
            return None;
        };
        (feed.url().as_ref() == Some(url)).then_some(feed)
    }

    /// Intervalle minimal d'actualisation, en minutes. La NVD demande de ne pas
    /// revenir plus d'une fois toutes les deux heures ; GitHub accepte 60
    /// requêtes par heure, toutes sources confondues.
    pub fn min_interval_minutes(&self) -> u32 {
        match self {
            Self::Kev | Self::Github { .. } => 60,
            Self::Nvd { .. } => 120,
        }
    }

    /// Adresse demandée à ce passage : la NVD veut une période.
    pub fn request_url(&self, stored: &Url, now: i64) -> Url {
        let mut url = stored.clone();
        if let Self::Nvd { .. } = self {
            let date = |at: i64| {
                Timestamp::from_second(at)
                    .unwrap_or(Timestamp::UNIX_EPOCH)
                    .strftime("%Y-%m-%dT%H:%M:%S.000")
                    .to_string()
            };
            url.query_pairs_mut()
                .append_pair("pubStartDate", &date(now - nvd::WINDOW_DAYS * DAY_SECS))
                .append_pair("pubEndDate", &date(now))
                .append_pair("resultsPerPage", &MAX_ENTRIES_PER_FEED.to_string());
        }
        url
    }

    /// Articles tirés de la réponse, du plus récent au plus ancien.
    pub fn articles(&self, body: &[u8], now: i64) -> Result<Vec<NewArticle>, String> {
        let mut articles = match self {
            Self::Kev => kev::kev_articles(body, now)?,
            Self::Github { .. } => github::github_articles(body)?,
            Self::Nvd { .. } => nvd::nvd_articles(body)?,
        };
        articles.sort_by_key(|a| std::cmp::Reverse(a.published_at));
        articles.truncate(MAX_ENTRIES_PER_FEED);
        Ok(articles)
    }
}

#[cfg(test)]
mod tests;
