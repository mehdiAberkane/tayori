//! Validation des arguments envoyés par la fenêtre.

use super::articles::*;
use super::categories::*;
use super::reader::{sanitized, validate_open_url};
use super::settings::*;
use super::sources::*;
use crate::db::{ArticleScope, Database};
use crate::refresh::schedule::{MAX_INTERVAL_MINUTES, MIN_INTERVAL_MINUTES};

#[test]
fn le_contenu_enregistre_est_nettoye_et_ses_liens_relus_par_numero() {
    use crate::db::{NewArticle, NewSource};
    let mut db = Database::open_in_memory().unwrap();
    let source = db
        .insert_source(
            &NewSource {
                feed_url: "https://exemple.fr/feed".into(),
                site_url: None,
                title: "Exemple".into(),
                category_id: None,
                link_selector: None,
            },
            0,
        )
        .unwrap();
    db.insert_articles(
        source,
        &[NewArticle {
            guid: Some("1".into()),
            url: Some("https://exemple.fr/billets/1".into()),
            title: "Piège".into(),
            content: Some(
                r#"<p onclick="x()">a <a href="../doc">doc</a> <a href="javascript:x()">non</a></p>
                   <img src="img.png" onerror="x()"><script>x()</script>"#
                    .into(),
            ),
            ..NewArticle::default()
        }],
        0,
    )
    .unwrap();
    let id = db.list_articles(None, 1).unwrap()[0].id;

    let s = sanitized(&db, id).unwrap();
    assert_eq!(s.links.len(), 1);
    assert_eq!(s.links[0].as_str(), "https://exemple.fr/doc");
    assert_eq!(s.images[0].as_str(), "https://exemple.fr/billets/img.png");
    let json = serde_json::to_string(&s.nodes).unwrap();
    assert!(!json.contains("onclick") && !json.contains("javascript") && !json.contains("script"));
    assert!(sanitized(&db, 9999).is_err());
}

#[test]
fn les_reglages_hors_limites_sont_refuses() {
    assert_eq!(validate_interval(30), Ok(30));
    assert_eq!(
        validate_interval(MIN_INTERVAL_MINUTES),
        Ok(MIN_INTERVAL_MINUTES)
    );
    assert!(validate_interval(MIN_INTERVAL_MINUTES - 1).is_err());
    assert!(validate_interval(MAX_INTERVAL_MINUTES + 1).is_err());
    assert_eq!(validate_keep_read_days(0), Ok(0));
    assert!(validate_keep_read_days(MAX_KEEP_READ_DAYS + 1).is_err());
}

#[test]
fn un_nom_de_categorie_est_nettoye_et_borne() {
    assert_eq!(validate_category_name("  IA  ").unwrap(), "IA");
    assert_eq!(validate_category_name("<i>Anime</i>").unwrap(), "Anime");
    assert_eq!(
        validate_category_name(&"x".repeat(200))
            .unwrap()
            .chars()
            .count(),
        MAX_CATEGORY_NAME_CHARS
    );
    assert!(validate_category_name("  ").is_err());
}

#[test]
fn seule_une_couleur_rrggbb_est_acceptee() {
    assert_eq!(validate_color(None).unwrap(), None);
    assert_eq!(
        validate_color(Some("#3A86FF")).unwrap().as_deref(),
        Some("#3a86ff")
    );
    for refusee in [
        "red",
        "#fff",
        "#12345g",
        "url(javascript:alert(1))",
        "#123456; background:url(x)",
        "",
    ] {
        assert!(validate_color(Some(refusee)).is_err(), "{refusee}");
    }
}

#[test]
fn le_perimetre_envoye_par_la_fenetre_est_lu() {
    let lu = |json: &str| ArticleScope::from(serde_json::from_str::<Scope>(json).unwrap());
    assert_eq!(lu(r#"{"kind":"all"}"#), ArticleScope::All);
    assert_eq!(lu(r#"{"kind":"source","id":3}"#), ArticleScope::Source(3));
    assert_eq!(
        lu(r#"{"kind":"category","id":2}"#),
        ArticleScope::Category(Some(2))
    );
    assert_eq!(
        lu(r#"{"kind":"category","id":null}"#),
        ArticleScope::Category(None)
    );
    assert_eq!(lu(r#"{"kind":"kept"}"#), ArticleScope::Kept);
    assert!(serde_json::from_str::<Scope>(r#"{"kind":"autre"}"#).is_err());
}

#[test]
fn une_recherche_vide_ou_trop_longue_est_traitee() {
    assert_eq!(validate_search(None), Ok(None));
    assert_eq!(validate_search(Some("   ".into())), Ok(None));
    assert_eq!(
        validate_search(Some("rust".into())),
        Ok(Some("rust".into()))
    );
    assert!(validate_search(Some("x".repeat(MAX_SEARCH_CHARS + 1))).is_err());
}

#[test]
fn seules_les_adresses_http_s_sont_ouvertes() {
    assert!(validate_open_url("https://exemple.fr/article").is_ok());
    assert!(validate_open_url(" http://exemple.fr/a?b=c ").is_ok());
    for refusee in [
        "javascript:alert(1)",
        "file:///C:/Windows/System32/calc.exe",
        "data:text/html,<script>alert(1)</script>",
        "ftp://exemple.fr/x",
        "smb://serveur/partage",
        "https://moi:secret@exemple.fr/",
        "mailto:a@exemple.fr",
        "pas une adresse",
        "",
    ] {
        assert!(validate_open_url(refusee).is_err(), "{refusee}");
    }
}

#[test]
fn un_nom_de_source_est_nettoye_et_borne() {
    assert_eq!(validate_title("  Mon   blog  ").unwrap(), "Mon blog");
    assert_eq!(validate_title("<b>Gras</b>").unwrap(), "Gras");
    assert_eq!(
        validate_title(&"é".repeat(500)).unwrap().chars().count(),
        MAX_SOURCE_TITLE_CHARS
    );
    assert!(validate_title("   ").is_err());
    assert!(validate_title("<script>x</script>").is_err());
}

#[test]
fn une_adresse_de_flux_interne_ou_exotique_est_refusee() {
    assert_eq!(
        validate_feed_url(" https://exemple.fr/feed ")
            .unwrap()
            .as_str(),
        "https://exemple.fr/feed"
    );
    for refusee in [
        "exemple.fr/feed",
        "http://localhost/feed",
        "http://192.168.0.2/rss",
        "file:///etc/passwd",
        "javascript:alert(1)",
    ] {
        assert!(validate_feed_url(refusee).is_err(), "{refusee}");
    }
    let longue = format!("https://exemple.fr/{}", "a".repeat(MAX_URL_CHARS));
    assert!(validate_feed_url(&longue).is_err());
}

#[test]
fn une_adresse_de_site_invalide_est_simplement_oubliee() {
    assert_eq!(
        validate_site_url(Some("https://exemple.fr/")).as_deref(),
        Some("https://exemple.fr/")
    );
    assert_eq!(validate_site_url(Some("javascript:alert(1)")), None);
    assert_eq!(validate_site_url(Some("http://10.0.0.1/")), None);
    assert_eq!(validate_site_url(None), None);
}

#[test]
fn le_selecteur_d_une_page_suivie_est_verifie() {
    assert_eq!(validate_link_selector(None), Ok(None));
    assert_eq!(
        validate_link_selector(Some("  h2 a ")),
        Ok(Some("h2 a".to_owned()))
    );
    assert!(validate_link_selector(Some("")).is_err());
    assert!(validate_link_selector(Some("h2 >> a")).is_err());
}
