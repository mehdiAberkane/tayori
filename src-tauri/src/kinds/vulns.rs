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

use std::collections::BTreeSet;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::db::NewArticle;
use crate::feeds::{MAX_CONTENT_BYTES, MAX_ENTRIES_PER_FEED, MAX_SUMMARY_CHARS, clean_text};
use crate::products::Affected;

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

/// Le catalogue KEV remonte à 2021 : seuls les ajouts récents sont des articles.
const KEV_ARTICLE_DAYS: i64 = 90;
/// Jours de CVE demandés à la NVD à chaque passage : un PC éteint deux semaines
/// ne manque rien.
const NVD_WINDOW_DAYS: i64 = 14;
const DAY_SECS: i64 = 86_400;
/// CVE exploitées gardées, au plus (1 800 environ fin 2026).
const MAX_EXPLOITED: usize = 20_000;
/// CVE relevées dans un même article.
pub const MAX_CVES_PER_ARTICLE: usize = 50;
const MAX_REFERENCES: usize = 20;
const MAX_PACKAGES: usize = 30;
const MAX_KEYWORD_CHARS: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
                .append_pair("pubStartDate", &date(now - NVD_WINDOW_DAYS * DAY_SECS))
                .append_pair("pubEndDate", &date(now))
                .append_pair("resultsPerPage", &MAX_ENTRIES_PER_FEED.to_string());
        }
        url
    }

    /// Articles tirés de la réponse, du plus récent au plus ancien.
    pub fn articles(&self, body: &[u8], now: i64) -> Result<Vec<NewArticle>, String> {
        let mut articles = match self {
            Self::Kev => kev_articles(body, now)?,
            Self::Github { .. } => github_articles(body)?,
            Self::Nvd { .. } => nvd_articles(body)?,
        };
        articles.sort_by_key(|a| std::cmp::Reverse(a.published_at));
        articles.truncate(MAX_ENTRIES_PER_FEED);
        Ok(articles)
    }
}

// --- Identifiants CVE -----------------------------------------------------------

/// `raw` est exactement un identifiant CVE ; rendu en majuscules.
fn cve_id(raw: &str) -> Option<String> {
    let id = raw.trim().to_ascii_uppercase();
    (find_cve(&id) == Some((0, id.len()))).then_some(id)
}

/// Premier identifiant CVE de `text` : début et fin, en octets.
fn find_cve(text: &str) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let digits = |from: usize| {
        bytes[from.min(bytes.len())..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count()
    };
    let mut from = 0;
    while let Some(dash) = bytes[from..].iter().position(|&b| b == b'-') {
        let dash = from + dash;
        from = dash + 1;
        let Some(start) = dash.checked_sub(3) else {
            continue;
        };
        let alone = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
        if !alone || !bytes[start..dash].eq_ignore_ascii_case(b"cve") || digits(dash + 1) != 4 {
            continue;
        }
        let number = dash + 6;
        if bytes.get(dash + 5) == Some(&b'-') && (4..=7).contains(&digits(number)) {
            return Some((start, number + digits(number)));
        }
    }
    None
}

/// Identifiants CVE cités dans des textes, sans doublon, en nombre borné.
pub fn cited_cves(texts: &[&str]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for text in texts {
        let mut rest = *text;
        while let Some((start, end)) = find_cve(rest) {
            if found.len() >= MAX_CVES_PER_ARTICLE {
                return found;
            }
            found.insert(rest[start..end].to_ascii_uppercase());
            rest = &rest[end..];
        }
    }
    found
}

// --- Texte ----------------------------------------------------------------------

const UNREADABLE: &str = "la réponse de la source est illisible : son format a peut-être changé";

fn read<'a, T: Deserialize<'a>>(body: &'a [u8]) -> Result<T, String> {
    serde_json::from_slice(body).map_err(|_| UNREADABLE.to_owned())
}

/// Date ISO en secondes Unix ; sans fuseau, elle est en UTC.
fn date(raw: &str) -> Option<i64> {
    let full = match raw.len() {
        10 => format!("{raw}T00:00:00Z"),
        _ if raw.ends_with('Z') => raw.to_owned(),
        _ => format!("{raw}Z"),
    };
    full.parse::<Timestamp>().ok().map(|t| t.as_second())
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Espaces regroupés, coupé à `max` caractères. Ces textes ne sont pas du HTML :
/// un `<script>` cité dans un avis est à garder tel quel.
fn plain(text: &str, max: usize) -> String {
    let mut out = String::new();
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
        if out.len() > max * 4 {
            break;
        }
    }
    out.chars().take(max).collect()
}

/// Contenu d'article en HTML, écrit morceau par morceau dans une limite de taille.
#[derive(Default)]
struct Content(String);

impl Content {
    fn push(&mut self, html: &str) {
        if self.0.len() + html.len() <= MAX_CONTENT_BYTES {
            self.0.push_str(html);
        }
    }

    /// Un paragraphe par bloc de texte séparé par une ligne vide.
    fn paragraphs(&mut self, text: &str) {
        for block in text.replace("\r\n", "\n").split("\n\n") {
            if !block.trim().is_empty() {
                self.push(&format!("<p>{}</p>", escape(block.trim())));
            }
        }
    }

    fn list(&mut self, title: &str, items: impl Iterator<Item = String>) {
        let items: String = items.map(|i| format!("<li>{i}</li>")).collect();
        if !items.is_empty() {
            self.push(&format!("<p>{title}</p><ul>{items}</ul>"));
        }
    }

    fn references<'a>(&mut self, urls: impl Iterator<Item = &'a str>) {
        let links = urls
            .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
            .take(MAX_REFERENCES)
            .map(|u| format!("<a href=\"{0}\">{0}</a>", escape(u)));
        self.list("Références", links);
    }
}

fn score(value: Option<f64>, max: f64) -> Option<f64> {
    value.filter(|v| v.is_finite() && *v > 0.0 && *v <= max)
}

// --- CISA KEV -------------------------------------------------------------------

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

fn kev_articles(body: &[u8], now: i64) -> Result<Vec<NewArticle>, String> {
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

// --- GitHub ---------------------------------------------------------------------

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
        .map(|e| Affected::package(e, name, range))
        .into_iter()
        .chain(Affected::product(name))
        .collect()
}

fn github_articles(body: &[u8]) -> Result<Vec<NewArticle>, String> {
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

// --- NVD ------------------------------------------------------------------------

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

fn nvd_articles(body: &[u8]) -> Result<Vec<NewArticle>, String> {
    let nvd: Nvd = read(body)?;
    if nvd.total_results > nvd.vulnerabilities.len() {
        // La NVD rend les plus anciennes d'abord : il manquerait les nouvelles.
        return Err(format!(
            "mot-clé trop large : {} CVE en {NVD_WINDOW_DAYS} jours, {MAX_ENTRIES_PER_FEED} au plus ; \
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
                advisory: Some(cve.metrics.advisory()),
                affected: cve.affected(),
                guid: Some(id),
            })
        })
        .collect())
}
