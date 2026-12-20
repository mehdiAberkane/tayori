//! Catalogue KEV de la CISA : failles dont l'exploitation est constatée.

use serde::Deserialize;

use super::DAY_SECS;
use super::cve::cve_id;
use super::text::{Content, UNREADABLE, date, plain, read};
use crate::db::NewArticle;
use crate::feeds::MAX_SUMMARY_CHARS;
use crate::products::Affected;

/// Le catalogue remonte à 2021 : seuls les ajouts récents sont des articles.
const KEV_ARTICLE_DAYS: i64 = 90;
/// CVE exploitées gardées, au plus (1 800 environ fin 2026).
const MAX_EXPLOITED: usize = 20_000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Kev {
    vulnerabilities: Vec<KevEntry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KevEntry {
    #[serde(rename = "cveID")]
    cve_id: String,
    #[serde(default)]
    vendor_project: String,
    #[serde(default)]
    product: String,
    #[serde(default)]
    vulnerability_name: String,
    #[serde(default)]
    date_added: String,
    #[serde(default)]
    short_description: String,
    #[serde(default)]
    required_action: String,
    #[serde(default)]
    known_ransomware_campaign_use: String,
}

/// Toutes les CVE du catalogue. Un catalogue vide est une erreur : il ne doit pas
/// effacer la liste déjà connue.
pub fn exploited_cves(body: &[u8]) -> Result<Vec<String>, String> {
    let kev: Kev = read(body)?;
    let ids: Vec<String> = kev
        .vulnerabilities
        .iter()
        .filter_map(|v| cve_id(&v.cve_id))
        .take(MAX_EXPLOITED)
        .collect();
    if ids.is_empty() {
        return Err(UNREADABLE.to_owned());
    }
    Ok(ids)
}

pub(super) fn kev_articles(body: &[u8], now: i64) -> Result<Vec<NewArticle>, String> {
    let kev: Kev = read(body)?;
    let oldest = now - KEV_ARTICLE_DAYS * DAY_SECS;
    Ok(kev
        .vulnerabilities
        .into_iter()
        .filter_map(|v| {
            let id = cve_id(&v.cve_id)?;
            let added = date(&v.date_added).filter(|&d| d >= oldest)?;
            let mut content = Content::default();
            content.paragraphs(&v.short_description);
            if v.known_ransomware_campaign_use
                .eq_ignore_ascii_case("known")
            {
                content.push("<p><strong>Utilisée par des rançongiciels.</strong></p>");
            }
            if !v.required_action.trim().is_empty() {
                content.push("<p>Action demandée par la CISA :</p>");
                content.paragraphs(&v.required_action);
            }
            Some(NewArticle {
                url: Some(format!("https://nvd.nist.gov/vuln/detail/{id}")),
                title: plain(&format!("{id} : {}", v.vulnerability_name), 300),
                summary: Some(plain(&v.short_description, MAX_SUMMARY_CHARS)),
                author: None,
                published_at: Some(added),
                content: Some(content.0),
                // La CISA ne note pas la sévérité : être dans ce catalogue
                // suffit à dire que la faille est exploitée.
                image: None,
                advisory: None,
                affected: [&v.vendor_project, &v.product]
                    .into_iter()
                    .filter_map(|name| Affected::product(name))
                    .collect(),
                guid: Some(id),
            })
        })
        .collect())
}
