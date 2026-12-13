use serde_json::{Value, json};
use url::Url;

use super::vulns::*;
use crate::db::NewArticle;

/// 12 décembre 2026, 00:00 UTC.
const NOW: i64 = 1_797_033_600;

fn github(ecosystem: &str) -> Provider {
    Provider::Github {
        ecosystem: ecosystem.to_owned(),
    }
}

fn nvd(keyword: &str) -> Provider {
    Provider::Nvd {
        keyword: keyword.to_owned(),
    }
}

fn feed(provider: &Provider) -> (VulnFeed, Url) {
    let url = Url::parse(&provider.source().unwrap().0).unwrap();
    (VulnFeed::from_url(&url).unwrap(), url)
}

fn articles(provider: &Provider, body: &Value) -> Result<Vec<NewArticle>, String> {
    feed(provider).0.articles(body.to_string().as_bytes(), NOW)
}

// --- Adresses -----------------------------------------------------------------

#[test]
fn chaque_source_est_reconnue_a_son_adresse() {
    assert_eq!(feed(&Provider::Kev).0, VulnFeed::Kev);
    for (id, name) in ECOSYSTEMS {
        assert_eq!(feed(&github(id)).0, VulnFeed::Github { ecosystem: id });
        assert!(github(id).source().unwrap().1.contains(name));
    }
    let (kind, url) = feed(&nvd("  Home   Assistant "));
    assert_eq!(
        kind,
        VulnFeed::Nvd {
            keyword: "Home Assistant".to_owned()
        }
    );
    assert!(url.as_str().ends_with("?keywordSearch=Home+Assistant"));
    for certfr in [Provider::CertfrAvis, Provider::CertfrAlertes] {
        let url = certfr.source().unwrap().0;
        assert!(is_watched(&url));
        assert_eq!(VulnFeed::from_url(&Url::parse(&url).unwrap()), None);
    }
}

#[test]
fn une_adresse_fabriquee_n_est_pas_reconnue() {
    for url in [
        "https://api.github.com/advisories",
        "https://api.github.com/advisories?ecosystem=npm",
        "https://api.github.com/advisories?type=reviewed&ecosystem=npm&sort=published&per_page=100&page=9",
        "https://api.github.com/advisories?type=reviewed&ecosystem=cobol&sort=published&per_page=100",
        "https://services.nvd.nist.gov/rest/json/cves/2.0",
        "https://services.nvd.nist.gov/rest/json/cves/2.0?keywordSearch=a%26b",
        "https://services.nvd.nist.gov/rest/json/cves/2.0?keywordSearch=docker&apiKey=x",
        "https://www.cisa.gov/",
        "https://exemple.fr/feed",
    ] {
        assert_eq!(VulnFeed::from_url(&Url::parse(url).unwrap()), None, "{url}");
        assert!(!is_watched(url));
    }
}

#[test]
fn un_choix_invalide_est_refuse() {
    assert!(github("cobol").source().is_err());
    for bad in ["", " a ", "é té", "a&apiKey=b", "a\"b", &"a".repeat(61)] {
        assert!(nvd(bad).source().is_err(), "{bad}");
    }
    assert!(nvd("C++ log4j-2.x").source().is_ok());
}

#[test]
fn la_nvd_est_interrogee_par_periode_et_les_autres_telles_quelles() {
    let (kind, url) = feed(&nvd("docker"));
    assert_eq!(
        kind.request_url(&url, NOW).query(),
        Some(
            "keywordSearch=docker&pubStartDate=2026-11-28T00%3A00%3A00.000\
             &pubEndDate=2026-12-12T00%3A00%3A00.000&resultsPerPage=500"
        )
    );
    assert_eq!(kind.min_interval_minutes(), 120);
    let (kind, url) = feed(&github("npm"));
    assert_eq!(kind.request_url(&url, NOW), url);
}

// --- CVE citées -----------------------------------------------------------------

#[test]
fn les_cve_citees_sont_relevees() {
    let found = cited_cves(&[
        "CVE-2026-1234, cve-2021-44228. (CVE-2026-1234) é-CVE-2024-3094",
        "XCVE-2026-1111 CVE-26-1234 CVE-2026-12 CVE-2026-12345678 CVE- - CVE",
    ]);
    let found: Vec<&str> = found.iter().map(String::as_str).collect();
    assert_eq!(found, ["CVE-2021-44228", "CVE-2024-3094", "CVE-2026-1234"]);
}

#[test]
fn le_nombre_de_cve_par_article_est_borne() {
    let text: String = (1000..9999).map(|n| format!("CVE-2026-{n} ")).collect();
    assert_eq!(cited_cves(&[&text]).len(), MAX_CVES_PER_ARTICLE);
}

// --- CISA KEV -------------------------------------------------------------------

fn kev() -> Value {
    json!({ "count": 3, "vulnerabilities": [
        { "cveID": "CVE-2021-44228", "vulnerabilityName": "Log4Shell", "dateAdded": "2021-12-10",
          "shortDescription": "Vieille." },
        { "cveID": "CVE-2026-140097", "vulnerabilityName": "Vite Vulnerability",
          "dateAdded": "2026-12-11", "shortDescription": "Vite <script>alert(1)</script> & co.",
          "requiredAction": "Apply mitigations.", "knownRansomwareCampaignUse": "Known" },
        { "cveID": "pas une CVE", "dateAdded": "2026-12-11" },
    ]})
}

#[test]
fn le_catalogue_kev_donne_ses_ajouts_recents() {
    let found = articles(&Provider::Kev, &kev()).unwrap();
    assert_eq!(found.len(), 1);
    let a = &found[0];
    assert_eq!(a.title, "CVE-2026-140097 : Vite Vulnerability");
    assert_eq!(a.published_at, Some(NOW - 86_400));
    assert_eq!(
        a.url.as_deref(),
        Some("https://nvd.nist.gov/vuln/detail/CVE-2026-140097")
    );
    let content = a.content.as_deref().unwrap();
    assert!(content.contains("Vite &lt;script&gt;alert(1)&lt;/script&gt; &amp; co."));
    assert!(content.contains("rançongiciels"));
}

#[test]
fn toutes_les_cve_du_catalogue_sont_connues_mais_jamais_un_catalogue_vide() {
    assert_eq!(
        exploited_cves(kev().to_string().as_bytes()).unwrap(),
        ["CVE-2021-44228", "CVE-2026-140097"]
    );
    for bad in ["", "<html>", "{}", r#"{"vulnerabilities":[]}"#] {
        assert!(exploited_cves(bad.as_bytes()).is_err(), "{bad}");
    }
}

// --- GitHub ---------------------------------------------------------------------

#[test]
fn un_avis_github_porte_severite_scores_et_paquets() {
    let body = json!([
        { "ghsa_id": "GHSA-aaaa", "cve_id": "CVE-2026-87007",
          "html_url": "https://github.com/advisories/GHSA-aaaa",
          "summary": "SSRF dans <crw>", "description": "Un.\r\n\r\nDeux <img src=x onerror=y>.",
          "severity": "high", "published_at": "2026-12-11T22:24:21Z", "withdrawn_at": null,
          "vulnerabilities": [
            { "package": { "ecosystem": "rust", "name": "crw" },
              "vulnerable_version_range": "<= 0.29.0", "first_patched_version": "0.30.0" },
            { "package": { "ecosystem": "rust", "name": "autre" },
              "vulnerable_version_range": null, "first_patched_version": null },
          ],
          "references": ["https://exemple.fr/a\"b", "javascript:alert(1)"],
          "cvss_severities": { "cvss_v3": { "score": 7.5 }, "cvss_v4": { "score": 0.0 } },
          "epss": { "percentage": 0.01329 } },
        { "ghsa_id": "GHSA-retire", "withdrawn_at": "2026-12-11T22:24:21Z" },
        { "ghsa_id": "GHSA-nu", "cve_id": null, "html_url": "https://pirate.example/",
          "description": null, "severity": "unknown", "published_at": null, "withdrawn_at": null,
          "cvss_severities": null, "epss": null, "vulnerabilities": null, "references": null },
    ]);
    let found = articles(&github("rust"), &body).unwrap();
    assert_eq!(found.len(), 2);
    let a = &found[0];
    assert_eq!(a.title, "SSRF dans <crw>");
    assert_eq!(
        a.advisory,
        Some(Advisory {
            severity: Some(Severity::High),
            cvss: Some(7.5),
            epss: Some(0.01329)
        })
    );
    let content = a.content.as_deref().unwrap();
    assert!(content.contains("CVE-2026-87007"));
    assert!(content.contains("<strong>crw</strong> &lt;= 0.29.0 (corrigé en 0.30.0)"));
    assert!(content.contains("<strong>autre</strong> ? (pas de correctif)"));
    assert!(content.contains("<p>Deux &lt;img src=x onerror=y&gt;.</p>"));
    assert!(content.contains("href=\"https://exemple.fr/a&quot;b\""));
    assert!(!content.contains("javascript:"));
    let affected: Vec<_> = a
        .affected
        .iter()
        .map(|p| (p.ecosystem.as_str(), p.name.as_str(), p.range.as_str()))
        .collect();
    assert_eq!(
        affected,
        [
            ("rust", "crw", "<= 0.29.0"),
            ("", "crw", ""),
            ("rust", "autre", ""),
            ("", "autre", "")
        ]
    );
    // Sans score ni adresse de GitHub : rien d'inventé.
    assert_eq!(found[1].advisory, Some(Advisory::default()));
    assert_eq!(found[1].url, None);
}

// --- NVD ------------------------------------------------------------------------

fn cve(id: &str, published: &str, metrics: &Value) -> Value {
    json!({ "cve": { "id": id, "published": published, "vulnStatus": "Received",
        "descriptions": [{ "lang": "es", "value": "Hola" }, { "lang": "en", "value": "A flaw." }],
        "metrics": metrics, "references": [{ "url": "https://exemple.fr" }] } })
}

#[test]
fn la_nvd_donne_la_note_la_plus_recente_et_les_dernieres_cve_d_abord() {
    let v31 = |score: f64, level: &str, kind: &str| json!({ "type": kind, "cvssData": { "baseScore": score, "baseSeverity": level } });
    let mut rejected = cve("CVE-2026-0004", "2026-12-10T00:00:00.000", &json!({}));
    rejected["cve"]["vulnStatus"] = json!("Rejected");
    let body = json!({ "totalResults": 4, "vulnerabilities": [
        cve("CVE-2026-0001", "2026-12-01T00:00:00.000", &json!({
            "cvssMetricV31": [v31(5.0, "MEDIUM", "Secondary"), v31(9.8, "CRITICAL", "Primary")],
            "cvssMetricV2": [{ "cvssData": { "baseScore": 2.0 }, "baseSeverity": "LOW" }],
        })),
        cve("CVE-2026-0002", "2026-12-02T10:00:00.183", &json!({
            "cvssMetricV2": [{ "cvssData": { "baseScore": 2.0 }, "baseSeverity": "LOW" }],
        })),
        cve("CVE-2026-0003", "2026-12-03T00:00:00.000", &json!({})),
        rejected,
    ]});
    let found = articles(&nvd("docker"), &body).unwrap();
    let seen: Vec<_> = found
        .iter()
        .map(|a| {
            let s = a.advisory.unwrap();
            (a.guid.as_deref().unwrap(), s.severity, s.cvss)
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("CVE-2026-0003", None, None),
            ("CVE-2026-0002", Some(Severity::Low), Some(2.0)),
            ("CVE-2026-0001", Some(Severity::Critical), Some(9.8)),
        ]
    );
    assert_eq!(found[0].title, "CVE-2026-0003 : A flaw.");
}

#[test]
fn un_mot_cle_trop_large_est_signale() {
    let body = json!({ "totalResults": 1200, "vulnerabilities": [] });
    let err = articles(&nvd("linux"), &body).unwrap_err();
    assert!(err.contains("trop large") && err.contains("1200"));
}

#[test]
fn une_reponse_inattendue_est_une_erreur() {
    for provider in [Provider::Kev, github("npm"), nvd("docker")] {
        for body in [&b""[..], b"<html>", b"{\"message\":\"rate limit\"}"] {
            assert!(feed(&provider).0.articles(body, NOW).is_err());
        }
    }
}

/// Vraies bases, par le vrai client réseau : `cargo test bases_reelles -- --ignored`.
#[tokio::test]
#[ignore = "réseau"]
async fn les_bases_reelles_se_lisent() {
    use crate::net::{Fetch, Fetcher};
    let now = crate::commands::now();
    let fetcher = Fetcher::new().unwrap();
    for provider in [Provider::Kev, github("npm"), github("rust"), nvd("docker")] {
        let (kind, url) = feed(&provider);
        let got = fetcher
            .fetch(&kind.request_url(&url, now), crate::feeds::MAX_FEED_BYTES)
            .await
            .unwrap();
        let found = kind.articles(&got.body, now).unwrap();
        println!(
            "{provider:?} : {} octets, {} articles",
            got.body.len(),
            found.len()
        );
        for a in found.iter().take(2) {
            println!("  {} {:?} {:?}", a.title, a.advisory, a.url);
        }
        assert!(!found.is_empty());
    }
}

#[test]
fn la_nvd_et_kev_nomment_editeurs_et_produits() {
    let mut item = cve("CVE-2026-0001", "2026-12-01T00:00:00.000", &json!({}));
    item["cve"]["affected"] = json!([{ "affectedData": [
        { "vendor": "home-assistant", "product": "Core" }, { "vendor": "n/a", "product": null } ] }]);
    item["cve"]["configurations"] = json!([{ "nodes": [{ "cpeMatch": [
        { "vulnerable": true, "criteria": "cpe:2.3:a:mariadb:maria\\:db_x:10:*:*:*:*:*:*:*" },
        { "vulnerable": false, "criteria": "cpe:2.3:o:linux:linux_kernel:-:*:*:*:*:*:*:*" },
        { "vulnerable": true, "criteria": "n'importe quoi" } ] }] }]);
    let body = json!({ "totalResults": 1, "vulnerabilities": [item] });
    let found = articles(&nvd("docker"), &body).unwrap();
    let names =
        |a: &NewArticle| -> Vec<String> { a.affected.iter().map(|p| p.name.clone()).collect() };
    assert_eq!(
        names(&found[0]),
        ["core", "home assistant", "maria db x", "mariadb"]
    );

    let mut body = kev();
    body["vulnerabilities"][1]["vendorProject"] = json!("Vite");
    body["vulnerabilities"][1]["product"] = json!("Dev Server");
    let found = articles(&Provider::Kev, &body).unwrap();
    assert_eq!(names(&found[0]), ["vite", "dev server"]);
}
