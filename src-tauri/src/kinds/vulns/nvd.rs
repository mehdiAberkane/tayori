//! Base NVD.

use std::collections::BTreeSet;

use serde::Deserialize;

use super::cve::cve_id;
use super::text::{Content, date, plain, read, score};
use super::{Advisory, Severity};
use crate::db::NewArticle;
use crate::feeds::{MAX_ENTRIES_PER_FEED, MAX_SUMMARY_CHARS};
use crate::products::Affected;

/// Jours de CVE demandés à chaque passage : un PC éteint deux semaines ne manque
/// rien.
pub(super) const WINDOW_DAYS: i64 = 14;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Nvd {
    total_results: usize,
    vulnerabilities: Vec<NvdItem>,
}

#[derive(Deserialize)]
struct NvdItem {
    cve: NvdCve,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NvdCve {
    id: String,
    published: Option<String>,
    vuln_status: Option<String>,
    #[serde(default)]
    descriptions: Vec<NvdText>,
    #[serde(default)]
    metrics: NvdMetrics,
    #[serde(default)]
    references: Vec<NvdReference>,
    #[serde(default)]
    affected: Vec<NvdAffected>,
    #[serde(default)]
    configurations: Vec<NvdConfiguration>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NvdAffected {
    #[serde(default)]
    affected_data: Vec<NvdProduct>,
}

#[derive(Deserialize)]
struct NvdProduct {
    vendor: Option<String>,
    product: Option<String>,
}

#[derive(Deserialize)]
struct NvdConfiguration {
    #[serde(default)]
    nodes: Vec<NvdNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NvdNode {
    #[serde(default)]
    cpe_match: Vec<NvdCpe>,
}

#[derive(Deserialize)]
struct NvdCpe {
    #[serde(default)]
    vulnerable: bool,
    #[serde(default)]
    criteria: String,
}

impl NvdCve {
    /// Éditeurs et produits, sans doublon : une même CVE peut lister des
    /// centaines de versions.
    fn affected(&self) -> Vec<Affected> {
        let declared = self
            .affected
            .iter()
            .flat_map(|a| &a.affected_data)
            .flat_map(|p| [p.vendor.clone(), p.product.clone()])
            .flatten();
        let cpes = self
            .configurations
            .iter()
            .flat_map(|c| &c.nodes)
            .flat_map(|n| &n.cpe_match)
            .filter(|c| c.vulnerable)
            .flat_map(|c| cpe_names(&c.criteria));
        let names: BTreeSet<String> = declared.chain(cpes).collect();
        names.iter().filter_map(|n| Affected::product(n)).collect()
    }
}

#[derive(Deserialize)]
struct NvdText {
    lang: String,
    value: String,
}

#[derive(Deserialize)]
struct NvdReference {
    url: String,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct NvdMetrics {
    cvss_metric_v40: Vec<NvdMetric>,
    cvss_metric_v31: Vec<NvdMetric>,
    cvss_metric_v30: Vec<NvdMetric>,
    cvss_metric_v2: Vec<NvdMetric>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NvdMetric {
    #[serde(rename = "type")]
    kind: Option<String>,
    cvss_data: NvdCvss,
    /// CVSS 2 : le niveau est ici, pas dans `cvssData`.
    base_severity: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NvdCvss {
    base_score: Option<f64>,
    base_severity: Option<String>,
}

impl NvdMetrics {
    /// La version de CVSS la plus récente, et sa note principale.
    fn advisory(&self) -> Advisory {
        let metric = [
            &self.cvss_metric_v40,
            &self.cvss_metric_v31,
            &self.cvss_metric_v30,
            &self.cvss_metric_v2,
        ]
        .into_iter()
        .find_map(|all| {
            all.iter()
                .find(|m| m.kind.as_deref() == Some("Primary"))
                .or(all.first())
        });
        metric.map_or_else(Advisory::default, |m| Advisory {
            severity: m
                .cvss_data
                .base_severity
                .as_deref()
                .or(m.base_severity.as_deref())
                .and_then(Severity::parse),
            cvss: score(m.cvss_data.base_score, 10.0),
            epss: None,
        })
    }
}

/// Éditeur et produit d'un CPE 2.3 (`cpe:2.3:a:editeur:produit:…`). Un `:` du nom
/// y est précédé d'une barre oblique inverse.
fn cpe_names(criteria: &str) -> Vec<String> {
    let mut fields = vec![String::new()];
    let mut escaped = false;
    for c in criteria.chars().take(500) {
        match c {
            '\\' if !escaped => escaped = true,
            ':' if !escaped => fields.push(String::new()),
            _ => {
                escaped = false;
                if let Some(field) = fields.last_mut() {
                    field.push(c);
                }
            }
        }
    }
    fields.into_iter().skip(3).take(2).collect()
}

pub(super) fn nvd_articles(body: &[u8]) -> Result<Vec<NewArticle>, String> {
    let nvd: Nvd = read(body)?;
    if nvd.total_results > nvd.vulnerabilities.len() {
        // La NVD rend les plus anciennes d'abord : il manquerait les nouvelles.
        return Err(format!(
            "mot-clé trop large : {} CVE en {WINDOW_DAYS} jours, {MAX_ENTRIES_PER_FEED} au plus ; \
             choisissez un mot-clé plus précis",
            nvd.total_results
        ));
    }
    Ok(nvd
        .vulnerabilities
        .into_iter()
        .map(|item| item.cve)
        .filter(|cve| cve.vuln_status.as_deref() != Some("Rejected"))
        .filter_map(|cve| {
            let id = cve_id(&cve.id)?;
            let text = cve
                .descriptions
                .iter()
                .find(|d| d.lang == "en")
                .or(cve.descriptions.first())
                .map_or("", |d| d.value.as_str());
            let mut content = Content::default();
            content.paragraphs(text);
            content.references(cve.references.iter().map(|r| r.url.as_str()));
            Some(NewArticle {
                url: Some(format!("https://nvd.nist.gov/vuln/detail/{id}")),
                title: plain(&format!("{id} : {text}"), 160),
                summary: Some(plain(text, MAX_SUMMARY_CHARS)),
                author: None,
                published_at: cve.published.as_deref().and_then(date),
                content: Some(content.0),
                image: None,
                advisory: Some(cve.metrics.advisory()),
                affected: cve.affected(),
                guid: Some(id),
            })
        })
        .collect())
}
