//! Avis de sécurité de GitHub.

use serde::Deserialize;

use super::cve::cve_id;
use super::text::{Content, date, escape, plain, read, score};
use super::{Advisory, Severity};
use crate::db::NewArticle;
use crate::feeds::{MAX_SUMMARY_CHARS, clean_text};
use crate::products::Affected;

/// Paquets listés dans le contenu d'un avis.
const MAX_PACKAGES: usize = 30;

#[derive(Deserialize)]
struct GithubAdvisory {
    ghsa_id: String,
    cve_id: Option<String>,
    html_url: Option<String>,
    #[serde(default)]
    summary: String,
    description: Option<String>,
    severity: Option<String>,
    published_at: Option<String>,
    withdrawn_at: Option<String>,
    cvss_severities: Option<GithubScores>,
    epss: Option<GithubEpss>,
    #[serde(default)]
    vulnerabilities: Option<Vec<GithubPackage>>,
    #[serde(default)]
    references: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct GithubScores {
    cvss_v3: Option<GithubScore>,
    cvss_v4: Option<GithubScore>,
}

#[derive(Deserialize)]
struct GithubScore {
    score: Option<f64>,
}

#[derive(Deserialize)]
struct GithubEpss {
    percentage: Option<f64>,
}

#[derive(Deserialize)]
struct GithubPackage {
    package: Option<GithubPackageName>,
    vulnerable_version_range: Option<String>,
    first_patched_version: Option<String>,
}

#[derive(Deserialize)]
struct GithubPackageName {
    ecosystem: Option<String>,
    name: Option<String>,
}

/// Le paquet avec sa plage de versions, et son nom seul pour les produits donnés
/// à la main.
fn github_affected(p: &GithubPackage) -> Vec<Affected> {
    let Some(package) = &p.package else {
        return Vec::new();
    };
    let name = package.name.as_deref().unwrap_or_default();
    let range = p.vulnerable_version_range.as_deref().unwrap_or_default();
    let ecosystem = package.ecosystem.as_deref().filter(|e| !e.is_empty());
    ecosystem
        .filter(|_| !name.is_empty())
        .and_then(|e| Affected::package(e, name, range))
        .into_iter()
        .chain(Affected::product(name))
        .collect()
}

pub(super) fn github_articles(body: &[u8]) -> Result<Vec<NewArticle>, String> {
    let advisories: Vec<GithubAdvisory> = read(body)?;
    Ok(advisories
        .into_iter()
        .filter(|a| a.withdrawn_at.is_none())
        .map(|a| {
            let mut content = Content::default();
            if let Some(id) = a.cve_id.as_deref().and_then(cve_id) {
                content.push(&format!("<p>{id}</p>"));
            }
            let packages = a.vulnerabilities.unwrap_or_default();
            content.list(
                "Paquets touchés",
                packages.iter().take(MAX_PACKAGES).filter_map(|p| {
                    let name = p.package.as_ref()?.name.as_deref()?;
                    let range = p.vulnerable_version_range.as_deref().unwrap_or("?");
                    let fix = p.first_patched_version.as_deref().map_or_else(
                        || "pas de correctif".to_owned(),
                        |v| format!("corrigé en {}", escape(&plain(v, 60))),
                    );
                    Some(format!(
                        "<strong>{}</strong> {} ({fix})",
                        escape(&plain(name, 200)),
                        escape(&plain(range, 100))
                    ))
                }),
            );
            let affected = packages.iter().flat_map(github_affected).collect();
            let description = a.description.unwrap_or_default();
            content.paragraphs(&description);
            let references = a.references.unwrap_or_default();
            content.references(references.iter().map(String::as_str));

            let scores = a.cvss_severities.as_ref();
            let v4 = scores.and_then(|s| s.cvss_v4.as_ref()?.score);
            let v3 = scores.and_then(|s| s.cvss_v3.as_ref()?.score);
            NewArticle {
                url: a
                    .html_url
                    .filter(|u| u.starts_with("https://github.com/advisories/")),
                title: plain(&a.summary, 300),
                summary: Some(plain(&description, MAX_SUMMARY_CHARS)),
                author: None,
                published_at: a.published_at.as_deref().and_then(date),
                content: Some(content.0),
                image: None,
                advisory: Some(Advisory {
                    severity: a.severity.as_deref().and_then(Severity::parse),
                    cvss: score(v4, 10.0).or(score(v3, 10.0)),
                    epss: score(a.epss.and_then(|e| e.percentage), 1.0),
                }),
                affected,
                guid: Some(clean_text(&a.ghsa_id)),
            }
        })
        .collect())
}
