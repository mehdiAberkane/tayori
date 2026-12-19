use serde_json::json;

use super::sbom::{Sbom, name_from_file, package, parse};
use super::version::is_affected;
use super::*;

#[test]
fn les_versions_se_comparent_aux_plages_de_github() {
    for (range, version, expected) in [
        ("< 8.0.0", "7.5.2", true),
        ("< 8.0.0", "8.0.0", false),
        ("< 8.0.0", "10.0.0", false),
        (">= 2.11.0, < 2.16.1", "2.16.0", true),
        (">= 2.11.0, < 2.16.1", "2.10.9", false),
        (">= 2.11.0, < 2.16.1", "v2.16.1", false),
        ("<= 0.65", "0.65.0", true),
        ("= 2.16.0", "2.16", true),
        ("= 2.16.0", "2.16.1", false),
        ("> 1.0", "1.0.1", true),
        // Préversions et suffixes.
        ("< 1.0.0", "1.0.0-beta.2", true),
        (">= 1.0.0", "1.0.0-rc1", false),
        ("< 2.0.0rc2", "2.0.0rc1", true),
        ("< 2.0.0rc2", "2.0.0", false),
        ("<= 1.2", "1.2.post1", false),
        ("< 5.3.1.Final", "5.3.1", false),
        ("< 1.4.2", "1.4.2+build.5", false),
        // Doute : touchée.
        ("", "1.0", true),
        ("< 1.0", "", true),
        ("< 1.0", "main", true),
        ("toutes", "1.0", true),
    ] {
        assert_eq!(
            is_affected(range, version),
            expected,
            "{version} dans {range}"
        );
    }
}

#[test]
fn les_adresses_de_paquets_deviennent_des_noms_github() {
    let p = |purl| package(purl).map(|p| (p.ecosystem, p.name, p.version));
    let is = |e: &str, n: &str, v: &str| Some((e.to_owned(), n.to_owned(), v.to_owned()));
    assert_eq!(p("pkg:cargo/serde@1.0.2"), is("rust", "serde", "1.0.2"));
    assert_eq!(
        p("pkg:npm/%40babel/core@7.1.0?x=y#z"),
        is("npm", "@babel/core", "7.1.0")
    );
    assert_eq!(
        p("pkg:npm/@babel/core@7.1.0"),
        is("npm", "@babel/core", "7.1.0")
    );
    assert_eq!(p("pkg:npm/@babel/core"), is("npm", "@babel/core", ""));
    assert_eq!(p("pkg:pypi/Foo_Bar.baz@1"), is("pip", "foo-bar-baz", "1"));
    assert_eq!(
        p("pkg:golang/github.com/gin-gonic/gin@v1.9.0"),
        is("go", "github.com/gin-gonic/gin", "v1.9.0")
    );
    assert_eq!(
        p("pkg:maven/org.apache.logging.log4j/log4j-core@2.14.1"),
        is("maven", "org.apache.logging.log4j:log4j-core", "2.14.1")
    );
    let commit = "pkg:github/actions/checkout@dfcb83b97731532d72be422cbc51ee64adb6fd56";
    assert_eq!(p(commit), is("actions", "actions/checkout", ""));
    for bad in [
        "",
        "pkg:",
        "pkg:cargo",
        "pkg:cargo/",
        "pkg:deb/debian/curl@8",
        "serde",
    ] {
        assert_eq!(p(bad), None, "{bad}");
    }
}

#[test]
fn un_sbom_donne_ses_dependances_meme_imbriquees() {
    let body = json!({ "bomFormat": "CycloneDX", "specVersion": "1.7",
        "metadata": { "component": { "name": "." } },
        "components": [
            { "name": "a", "purl": "pkg:npm/a@1.0.0", "components": [
                { "name": "b", "purl": "pkg:npm/b@2.0.0" } ] },
            { "name": "a", "purl": "pkg:npm/a@1.0.0" },
            { "name": "ci.yml", "type": "file" },
        ] });
    let sbom = parse(body.to_string().as_bytes()).unwrap();
    assert_eq!((sbom.packages.len(), sbom.ignored, sbom.name), (2, 1, None));
    let file = |f: &str| name_from_file(std::path::Path::new(f));
    assert_eq!(file("/x/tayori-sbom.cdx.json").as_deref(), Some("tayori"));
    assert_eq!(file("/x/bom.json").as_deref(), Some("bom"));
}

#[test]
fn un_autre_fichier_est_refuse() {
    for bad in [
        "",
        "<bom/>",
        "{}",
        r#"{"bomFormat":"SPDX"}"#,
        r#"{"bomFormat":"CycloneDX","components":[{"name":"x"}]}"#,
    ] {
        assert!(parse(bad.as_bytes()).is_err(), "{bad}");
    }
    let many: Vec<_> = (0..=MAX_PACKAGES_PER_PROJECT)
        .map(|n| json!({ "name": "x", "purl": format!("pkg:npm/x{n}@1") }))
        .collect();
    let body = json!({ "bomFormat": "CycloneDX", "components": many }).to_string();
    assert!(parse(body.as_bytes()).unwrap_err().contains("trop de"));
}

#[test]
fn un_produit_est_cite_en_entier_seulement() {
    let cites = |title, name: &str| title_cites(title, [product_name(name).as_str()].into_iter());
    assert!(cites(
        "Multiples vulnérabilités dans MariaDB (11 décembre 2026)",
        "mariadb"
    ));
    assert!(cites("Vulnérabilité dans home-assistant", "Home Assistant"));
    assert!(cites("CVE-2026-1 : Flaw in Node.js", "node js"));
    assert!(!cites("Vulnérabilité dans Django", "Go"));
    assert!(!cites("A flaw in C", "C++"));
    for bad in ["", " ", "é", "--", &"a".repeat(61)] {
        assert!(validate_product(bad).is_err(), "{bad}");
    }
    assert_eq!(
        validate_product("  Home   Assistant ").unwrap(),
        "Home Assistant"
    );
}

#[test]
fn deux_sbom_du_meme_nom_ne_s_ecrasent_pas_mais_un_reimport_remplace() {
    let mut db = Database::open_in_memory().unwrap();
    let sbom = |purls: &[&str]| Sbom {
        name: None,
        packages: purls.iter().filter_map(|p| package(p)).collect(),
        ignored: 0,
    };
    let bom = || Some("bom".to_owned());
    let first = sbom(&["pkg:npm/a@1", "pkg:npm/b@1"]);
    assert_eq!(
        save_sbom(&mut db, &first, bom(), None, 1).unwrap().name,
        "bom"
    );
    let second = save_sbom(&mut db, &first, bom(), None, 1).unwrap();
    assert_eq!(second.name, "bom (2)");
    let id = db.watchlist().unwrap().projects[0].id;
    save_sbom(&mut db, &sbom(&["pkg:npm/a@2"]), bom(), Some(id), 9).unwrap();
    let projects = db.watchlist().unwrap().projects;
    let seen: Vec<_> = projects
        .iter()
        .map(|p| (p.packages, p.imported_at))
        .collect();
    assert_eq!(seen, [(1, 9), (2, 1)]);
    assert!(save_sbom(&mut db, &first, bom(), Some(99), 1).is_err());
}

/// Ce qu'une source de vulnérabilités fait écrire en base a une borne (TAY-50) :
/// un nom trop long est ignoré plutôt que coupé, pour ne ressembler à aucun autre.
#[test]
fn un_produit_touche_au_nom_trop_long_est_ignore() {
    let long = "a".repeat(MAX_PACKAGE_NAME_CHARS);
    assert_eq!(Affected::product(&long).unwrap().name, long);
    assert_eq!(Affected::product(&format!("{long}b")), None);

    let package = Affected::package("npm", &long, &"<".repeat(500)).unwrap();
    assert_eq!(package.name, long);
    assert_eq!(package.range.chars().count(), 200);
    assert_eq!(Affected::package("npm", &format!("{long}b"), ""), None);
    assert_eq!(Affected::package(&"x".repeat(41), "lodash", ""), None);
    assert_eq!(
        Affected::package("NPM", "Lodash", "< 4.17.21"),
        Some(Affected {
            ecosystem: "npm".into(),
            name: "lodash".into(),
            range: "< 4.17.21".into(),
        })
    );
}

/// Les composants sont comptés pendant la lecture, imbriqués compris (TAY-48) :
/// un fichier fait de `{}` ne prend pas la place de millions de composants.
#[test]
fn un_sbom_aux_composants_trop_nombreux_est_refuse_pendant_la_lecture() {
    use super::sbom::MAX_SBOM_COMPONENTS;
    let document = |components: Vec<serde_json::Value>| {
        json!({ "bomFormat": "CycloneDX", "components": components }).to_string()
    };
    let valid = json!({ "purl": "pkg:npm/lodash@4.17.21" });
    // À la borne : lu, les composants vides sont simplement ignorés.
    let mut at_limit = vec![json!({}); MAX_SBOM_COMPONENTS - 1];
    at_limit.push(valid.clone());
    let sbom = parse(document(at_limit.clone()).as_bytes()).unwrap();
    assert_eq!(sbom.ignored, MAX_SBOM_COMPONENTS - 1);

    let too_many = format!("trop de composants dans ce SBOM ({MAX_SBOM_COMPONENTS} au plus)");
    at_limit.push(json!({}));
    assert_eq!(parse(document(at_limit).as_bytes()).unwrap_err(), too_many);
    // Imbriqués : 100 composants de 500 enfants font 50 100 composants.
    let nested = json!({ "components": vec![json!({}); 500] });
    assert_eq!(
        parse(document(vec![nested; 100]).as_bytes()).unwrap_err(),
        too_many
    );
    // Le compte repart de zéro à chaque fichier.
    assert!(parse(document(vec![valid]).as_bytes()).is_ok());
}
