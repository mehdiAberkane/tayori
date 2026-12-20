use super::backup::*;
use super::import::*;
use super::opml::{MAX_OPML_FEEDS, OpmlError, parse_opml};
use super::*;
use crate::db::{ArticleQuery, ArticleScope, Database, NewArticle, NewSource, Settings};

const NOW: i64 = 1_800_000_000;

const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<opml version="2.0">
  <head><title>Abonnements</title></head>
  <body>
    <outline text="IA">
      <outline type="rss" text="Blog IA" xmlUrl="https://ia.example.com/feed.xml" htmlUrl="https://ia.example.com/"/>
      <outline text="Recherche">
        <outline type="rss" title="Papiers &amp; notes" xmlUrl="https://papers.example.org/rss"/>
      </outline>
    </outline>
    <outline type="rss" text="Sans dossier" xmlUrl="https://loose.example.net/atom"/>
    <outline type="rss" text="Doublon" xmlUrl="https://ia.example.com/feed.xml"/>
    <outline type="rss" text="Piège" xmlUrl="javascript:alert(1)"/>
    <outline type="rss" text="Local" xmlUrl="http://127.0.0.1/feed"/>
  </body>
</opml>"#;

fn db() -> Database {
    Database::open_in_memory().unwrap()
}

fn source(db: &Database, url: &str, title: &str, category_id: Option<i64>) -> i64 {
    db.insert_source(
        &NewSource {
            feed_url: url.to_owned(),
            site_url: None,
            title: title.to_owned(),
            category_id,
            link_selector: None,
        },
        NOW,
    )
    .unwrap()
}

fn article(guid: &str) -> NewArticle {
    NewArticle {
        guid: Some(guid.to_owned()),
        url: Some(format!("https://example.com/{guid}")),
        title: format!("Article {guid}"),
        summary: Some("Résumé".to_owned()),
        author: None,
        published_at: Some(NOW - 100),
        content: Some("<p>contenu</p>".to_owned()),
        image: None,
        advisory: None,
        affected: Vec::new(),
    }
}

// ---- OPML : lecture ----

#[test]
fn opml_reads_nested_folders_innermost_category() {
    let feeds = parse_opml(SAMPLE.as_bytes()).unwrap();
    assert_eq!(feeds.len(), 6);
    assert_eq!(feeds[0].feed_url, "https://ia.example.com/feed.xml");
    assert_eq!(feeds[0].title, "Blog IA");
    assert_eq!(
        feeds[0].site_url.as_deref(),
        Some("https://ia.example.com/")
    );
    assert_eq!(feeds[0].category.as_deref(), Some("IA"));
    assert_eq!(feeds[1].title, "Papiers & notes");
    assert_eq!(feeds[1].category.as_deref(), Some("Recherche"));
    assert_eq!(feeds[2].category, None);
}

#[test]
fn opml_refuses_entities_and_doctype_tricks() {
    let xml = r#"<?xml version="1.0"?>
<!DOCTYPE opml [<!ENTITY a "aaaaaaaaaa"><!ENTITY b "&a;&a;&a;&a;&a;">]>
<opml version="2.0"><body><outline xmlUrl="https://e.com/&b;"/></body></opml>"#;
    assert_eq!(parse_opml(xml.as_bytes()), Err(OpmlError::Entities));
    let external = r#"<?xml version="1.0"?>
<!DOCTYPE opml [<!ENTITY x SYSTEM "file:///etc/passwd">]>
<opml><body><outline xmlUrl="&x;"/></body></opml>"#;
    assert_eq!(parse_opml(external.as_bytes()), Err(OpmlError::Entities));
}

#[test]
fn opml_refuses_non_opml_and_malformed() {
    assert_eq!(
        parse_opml(b"<html><body>bonjour</body></html>"),
        Err(OpmlError::NotOpml)
    );
    assert!(matches!(
        parse_opml(b"<opml><body><outline xmlUrl=\"https://a.com\"></body>"),
        Err(OpmlError::Malformed(_))
    ));
    assert!(parse_opml(b"pas du xml du tout <<<").is_err());
    assert!(parse_opml(b"").is_err());
}

#[test]
fn opml_refuses_too_large_too_many_too_deep() {
    let big = vec![b' '; opml::MAX_OPML_BYTES + 1];
    assert_eq!(parse_opml(&big), Err(OpmlError::TooLarge));

    let mut many = String::from("<opml><body>");
    for i in 0..=MAX_OPML_FEEDS {
        many.push_str(&format!("<outline xmlUrl=\"https://e.com/{i}\"/>"));
    }
    many.push_str("</body></opml>");
    assert_eq!(parse_opml(many.as_bytes()), Err(OpmlError::TooMany));

    let deep = format!(
        "<opml><body>{}{}</body></opml>",
        "<outline text=\"d\">".repeat(200),
        "</outline>".repeat(200)
    );
    assert_eq!(parse_opml(deep.as_bytes()), Err(OpmlError::TooDeep));
}

// ---- OPML : aperçu et import ----

#[test]
fn preview_marks_duplicates_invalid_and_existing() {
    let db = db();
    source(&db, "https://loose.example.net/atom", "Déjà là", None);
    let feeds = parse_opml(SAMPLE.as_bytes()).unwrap();
    let preview = preview_import(&db, &feeds).unwrap();
    let statuses: Vec<_> = preview.items.iter().map(|i| i.status.clone()).collect();
    assert_eq!(statuses[0], ImportStatus::New);
    assert_eq!(statuses[1], ImportStatus::New);
    assert_eq!(statuses[2], ImportStatus::Existing);
    assert_eq!(statuses[3], ImportStatus::Duplicate);
    assert!(matches!(statuses[4], ImportStatus::Invalid { .. }));
    assert!(matches!(statuses[5], ImportStatus::Invalid { .. }));
    assert_eq!(preview.new_sources, 2);
    assert_eq!(preview.existing, 2);
    assert_eq!(preview.invalid, 2);
    assert_eq!(preview.new_categories, vec!["IA", "Recherche"]);
    // L'aperçu n'écrit rien.
    assert_eq!(db.list_sources().unwrap().len(), 1);
    assert!(db.list_categories().unwrap().is_empty());
}

#[test]
fn import_adds_sources_and_categories_once() {
    let mut db = db();
    db.insert_category("ia", None).unwrap();
    let feeds = parse_opml(SAMPLE.as_bytes()).unwrap();
    let result = apply_import(&mut db, &feeds, NOW).unwrap();
    assert_eq!(result.added, 3);
    // « IA » existe déjà (casse différente) : seule « Recherche » est créée.
    assert_eq!(result.categories_created, 1);
    let sources = db.list_sources().unwrap();
    assert_eq!(sources.len(), 3);
    let cats = db.list_categories().unwrap();
    let ia = cats.iter().find(|c| c.name == "ia").unwrap();
    let blog = sources
        .iter()
        .find(|s| s.feed_url == "https://ia.example.com/feed.xml")
        .unwrap();
    assert_eq!(blog.category_id, Some(ia.id));

    // Réimporter le même fichier n'ajoute rien.
    let again = apply_import(&mut db, &feeds, NOW).unwrap();
    assert_eq!(again, ImportResult::default());
    assert_eq!(db.list_sources().unwrap().len(), 3);
}

#[test]
fn import_cleans_titles() {
    let mut db = db();
    let xml = r#"<opml><body>
<outline text="  &lt;b&gt;Gras&lt;/b&gt;  " xmlUrl="https://a.example.com/feed"/>
<outline text="" xmlUrl="https://b.example.com/feed"/>
</body></opml>"#;
    let feeds = parse_opml(xml.as_bytes()).unwrap();
    apply_import(&mut db, &feeds, NOW).unwrap();
    let titles: Vec<_> = db
        .list_sources()
        .unwrap()
        .into_iter()
        .map(|s| s.title)
        .collect();
    assert!(titles.iter().all(|t| !t.trim().is_empty()));
    assert!(titles.iter().any(|t| t == "b.example.com"));
}

#[test]
fn export_then_import_gives_back_the_same_sources() {
    let db = db();
    let ia = db.insert_category("IA & ML", Some("#0ea5e9")).unwrap();
    source(
        &db,
        "https://ia.example.com/feed.xml",
        "Blog & \"x\" l'IA",
        Some(ia),
    );
    source(&db, "https://loose.example.net/atom", "Libre", None);
    let xml = export_opml(&db).unwrap();
    assert!(xml.contains("Blog &amp; &quot;x&quot;"));

    let mut other = self::db();
    let feeds = parse_opml(xml.as_bytes()).unwrap();
    let result = apply_import(&mut other, &feeds, NOW).unwrap();
    assert_eq!(result.added, 2);
    assert_eq!(result.categories_created, 1);
    let mut got: Vec<_> = other
        .list_sources()
        .unwrap()
        .into_iter()
        .map(|s| (s.feed_url, s.title, s.category_id.is_some()))
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (
                "https://ia.example.com/feed.xml".to_owned(),
                "Blog & \"x\" l'IA".to_owned(),
                true
            ),
            (
                "https://loose.example.net/atom".to_owned(),
                "Libre".to_owned(),
                false
            ),
        ]
    );
    assert_eq!(other.list_categories().unwrap()[0].name, "IA & ML");
}

// ---- Sauvegarde ----

fn filled() -> Database {
    let mut db = db();
    let cat = db.insert_category("Sécurité", Some("#ef4444")).unwrap();
    let s = source(&db, "https://sec.example.com/feed", "Sécu", Some(cat));
    db.set_source_interval(s, Some(120)).unwrap();
    db.insert_articles(s, &[article("a"), article("b"), article("c")], NOW - 50)
        .unwrap();
    let ids: Vec<i64> = db
        .list_articles_page(&ArticleQuery {
            scope: ArticleScope::All,
            limit: 10,
            ..ArticleQuery::default()
        })
        .unwrap()
        .into_iter()
        .map(|a| a.id)
        .collect();
    db.set_read(ids[0], true, NOW).unwrap();
    db.set_kept(ids[1], true).unwrap();
    db.save_settings(&Settings {
        refresh_interval_minutes: 60,
        keep_read_days: 7,
        load_images: false,
        generic_user_agent: true,
    })
    .unwrap();
    db
}

#[test]
fn backup_round_trip_restores_everything() {
    let source_db = filled();
    let backup = build_backup(&source_db, NOW).unwrap();
    assert_eq!(backup.format, BACKUP_FORMAT);
    assert_eq!(backup.articles.len(), 2, "seuls les lus et gardés");
    let json = serde_json::to_vec(&backup).unwrap();

    let mut target = db();
    let parsed = parse_backup(&json).unwrap();
    let preview = preview_restore(&target, &parsed).unwrap();
    assert_eq!(preview.new_sources, 1);
    assert_eq!(preview.new_categories, 1);
    assert_eq!(preview.read_articles, 1);
    assert_eq!(preview.kept_articles, 1);
    assert!(
        target.list_sources().unwrap().is_empty(),
        "l'aperçu n'écrit rien"
    );

    let result = apply_restore(&mut target, &parsed, NOW).unwrap();
    assert_eq!(result.sources_added, 1);
    assert_eq!(result.categories_created, 1);
    assert_eq!(result.articles_restored, 2);

    assert_eq!(
        target.settings().unwrap(),
        Settings {
            refresh_interval_minutes: 60,
            keep_read_days: 7,
            load_images: false,
            generic_user_agent: true,
        }
    );
    let src = &target.list_sources().unwrap()[0];
    assert_eq!(src.refresh_interval_minutes, Some(120));
    let cat = &target.list_categories().unwrap()[0];
    assert_eq!(cat.color.as_deref(), Some("#ef4444"));
    assert_eq!(src.category_id, Some(cat.id));
    let articles = target
        .list_articles_page(&ArticleQuery {
            scope: ArticleScope::All,
            limit: 10,
            ..ArticleQuery::default()
        })
        .unwrap();
    assert_eq!(articles.iter().filter(|a| a.is_read).count(), 1);
    assert_eq!(articles.iter().filter(|a| a.is_kept).count(), 1);

    // Restaurer deux fois ne duplique rien.
    let again = apply_restore(&mut target, &parsed, NOW).unwrap();
    assert_eq!(again.sources_added, 0);
    assert_eq!(again.categories_created, 0);
    assert_eq!(target.list_sources().unwrap().len(), 1);
}

#[test]
fn restore_merges_without_deleting() {
    let backup = build_backup(&filled(), NOW).unwrap();
    let mut target = db();
    let mine = target.insert_category("Perso", None).unwrap();
    source(
        &target,
        "https://mine.example.com/feed",
        "À moi",
        Some(mine),
    );
    // Une source déjà suivie garde son nom.
    source(&target, "https://sec.example.com/feed", "Mon nom", None);
    let result = apply_restore(&mut target, &backup, NOW).unwrap();
    assert_eq!(result.sources_added, 0);
    let sources = target.list_sources().unwrap();
    assert_eq!(sources.len(), 2);
    assert!(sources.iter().any(|s| s.title == "Mon nom"));
    assert!(sources.iter().any(|s| s.title == "À moi"));
    assert_eq!(target.list_categories().unwrap().len(), 2);
}

#[test]
fn restore_skips_invalid_entries_and_settings() {
    let mut backup = build_backup(&filled(), NOW).unwrap();
    backup.settings.refresh_interval_minutes = 1;
    backup.sources[0].feed_url = "javascript:alert(1)".to_owned();
    backup.sources.push(BackupSource {
        load_full: false,
        feed_url: "http://192.168.1.1/feed".to_owned(),
        site_url: None,
        title: "Interne".to_owned(),
        category: None,
        refresh_interval_minutes: None,
        link_selector: None,
        notify: false,
    });
    backup.categories.push(BackupCategory {
        name: "Couleur piégée".to_owned(),
        color: Some("red;background:url(x)".to_owned()),
        notify: false,
    });
    let mut target = db();
    let preview = preview_restore(&target, &backup).unwrap();
    assert_eq!(preview.invalid_sources, 2);
    let result = apply_restore(&mut target, &backup, NOW).unwrap();
    assert_eq!(result.sources_added, 0);
    assert_eq!(result.articles_restored, 0, "leur source n'existe pas");
    assert_eq!(target.settings().unwrap(), Settings::default());
    let trap = target
        .list_categories()
        .unwrap()
        .into_iter()
        .find(|c| c.name == "Couleur piégée")
        .unwrap();
    assert_eq!(trap.color, None);
}

#[test]
fn restore_cleans_article_text_and_links() {
    let mut backup = build_backup(&filled(), NOW).unwrap();
    backup.articles[0].title = "<script>alert(1)</script>Titre".to_owned();
    backup.articles[0].url = Some("javascript:alert(1)".to_owned());
    backup.articles[0].received_at = NOW + 10_000_000;
    let mut target = db();
    apply_restore(&mut target, &backup, NOW).unwrap();
    let articles = target
        .list_articles_page(&ArticleQuery {
            scope: ArticleScope::All,
            limit: 10,
            ..ArticleQuery::default()
        })
        .unwrap();
    let a = articles.iter().find(|a| a.title.contains("Titre")).unwrap();
    assert!(!a.title.contains('<'));
    assert_eq!(a.url, None);
    assert!(a.received_at <= NOW, "pas de date dans le futur");
}

#[test]
fn backup_refuses_wrong_format_version_and_junk() {
    let mut backup = build_backup(&filled(), NOW).unwrap();
    assert!(parse_backup(&serde_json::to_vec(&backup).unwrap()).is_ok());
    backup.version = BACKUP_VERSION + 1;
    assert!(
        parse_backup(&serde_json::to_vec(&backup).unwrap())
            .unwrap_err()
            .contains("plus récente")
    );
    backup.version = BACKUP_VERSION;
    backup.format = "autre-chose".to_owned();
    assert!(parse_backup(&serde_json::to_vec(&backup).unwrap()).is_err());
    assert!(parse_backup(b"{}").is_err());
    assert!(parse_backup(b"not json").is_err());
    let big = vec![b' '; MAX_BACKUP_BYTES + 1];
    assert!(parse_backup(&big).is_err());
}

#[test]
fn read_capped_refuses_large_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.opml");
    std::fs::write(&path, vec![b'x'; 100]).unwrap();
    assert_eq!(read_capped(&path, 100).unwrap().len(), 100);
    assert!(read_capped(&path, 99).is_err());
    assert!(read_capped(&dir.path().join("absent"), 10).is_err());
}

// --- Pages suivies -------------------------------------------------------------

fn with_page(db: &Database) -> i64 {
    db.insert_source(
        &NewSource {
            feed_url: "https://page.example.com/actus".to_owned(),
            site_url: None,
            title: "Page suivie".to_owned(),
            category_id: None,
            link_selector: Some("article h2 a".to_owned()),
        },
        NOW,
    )
    .unwrap()
}

#[test]
fn opml_export_leaves_out_watched_pages() {
    let db = filled();
    with_page(&db);
    let opml = export_opml(&db).unwrap();
    assert!(opml.contains("https://sec.example.com/feed"));
    assert!(!opml.contains("page.example.com"), "{opml}");
}

#[test]
fn backup_keeps_watched_pages_with_their_selector() {
    let db = filled();
    with_page(&db);
    let backup = build_backup(&db, NOW).unwrap();
    assert_eq!(backup.version, BACKUP_VERSION);
    let json = serde_json::to_string(&backup).unwrap();
    assert!(json.contains(r#""linkSelector":"article h2 a""#), "{json}");
    // Un flux n'écrit pas de champ linkSelector.
    assert_eq!(json.matches("linkSelector").count(), 1);

    let mut target = db_empty();
    apply_restore(&mut target, &parse_backup(json.as_bytes()).unwrap(), NOW).unwrap();
    let sources = target.list_sources().unwrap();
    let page = sources
        .iter()
        .find(|s| s.feed_url == "https://page.example.com/actus")
        .unwrap();
    assert_eq!(page.kind, "page");
    assert_eq!(page.link_selector.as_deref(), Some("article h2 a"));
    let feed = sources
        .iter()
        .find(|s| s.feed_url == "https://sec.example.com/feed")
        .unwrap();
    assert_eq!(
        (feed.kind.as_str(), feed.link_selector.as_deref()),
        ("feed", None)
    );
}

#[test]
fn restore_reads_version_1_backups_and_skips_bad_selectors() {
    let mut backup = build_backup(&filled(), NOW).unwrap();
    // Sauvegarde de la version 1 : pas de champ linkSelector.
    backup.version = 1;
    let json = serde_json::to_string(&backup).unwrap();
    assert!(!json.contains("linkSelector"));
    let mut target = db_empty();
    let result = apply_restore(&mut target, &parse_backup(json.as_bytes()).unwrap(), NOW).unwrap();
    assert_eq!(result.sources_added, 1);

    // Un sélecteur invalide : la source est écartée, pas changée en flux.
    let mut backup = build_backup(&filled(), NOW).unwrap();
    backup.sources[0].link_selector = Some("h2 >> a".to_owned());
    let mut target = db_empty();
    let result = apply_restore(&mut target, &backup, NOW).unwrap();
    assert_eq!(result.sources_added, 0);
}

fn db_empty() -> Database {
    db()
}

#[test]
fn backup_keeps_keywords_and_notification_settings() {
    use crate::alerts::keywords::KeywordMode;
    let db = filled();
    let sec = db.list_sources().unwrap()[0].clone();
    db.set_source_notify(sec.id, true).unwrap();
    db.set_source_load_full(sec.id, true).unwrap();
    db.set_category_notify(sec.category_id.unwrap(), true)
        .unwrap();
    db.insert_keyword("CVE", KeywordMode::Watch, true, true)
        .unwrap();
    db.insert_keyword("sponsorisé", KeywordMode::Mute, false, false)
        .unwrap();
    let mut backup = build_backup(&db, NOW).unwrap();
    assert_eq!(backup.keywords.len(), 2);
    // Un mot-clé piégé ou vide est écarté à la restauration.
    backup.keywords.push(BackupKeyword {
        word: "  ".to_owned(),
        mode: KeywordMode::Watch,
        whole_word: false,
        notify: false,
    });
    let json = serde_json::to_vec(&backup).unwrap();

    let mut target = db_empty();
    apply_restore(&mut target, &parse_backup(&json).unwrap(), NOW).unwrap();
    assert!(target.list_sources().unwrap().iter().any(|s| s.load_full));
    let words: Vec<(String, bool)> = target
        .list_keywords()
        .unwrap()
        .into_iter()
        .map(|k| (k.word, k.notify))
        .collect();
    assert_eq!(
        words,
        [("CVE".to_owned(), true), ("sponsorisé".to_owned(), false)]
    );
    assert!(target.list_sources().unwrap()[0].notify);
    assert!(target.list_categories().unwrap()[0].notify);

    // Restaurer deux fois ne double rien.
    apply_restore(&mut target, &parse_backup(&json).unwrap(), NOW).unwrap();
    assert_eq!(target.count_keywords().unwrap(), 2);

    // Une sauvegarde plus ancienne, sans mots-clés, reste lisible.
    let old = serde_json::to_string(&backup)
        .unwrap()
        .replace(r#""keywords":"#, r#""ignored":"#);
    assert!(parse_backup(old.as_bytes()).unwrap().keywords.is_empty());
}

#[test]
fn une_sauvegarde_d_avant_le_user_agent_generique_reste_lisible() {
    let mut json = serde_json::to_value(build_backup(&filled(), NOW).unwrap()).unwrap();
    let settings = json["settings"].as_object_mut().unwrap();
    assert_eq!(settings.remove("genericUserAgent"), Some(true.into()));
    let parsed = parse_backup(&serde_json::to_vec(&json).unwrap()).unwrap();
    assert!(!parsed.settings.generic_user_agent);
    assert_eq!(parsed.settings.keep_read_days, 7);
}

#[test]
fn une_base_de_vulnerabilites_passe_par_la_sauvegarde_mais_pas_par_l_opml() {
    let provider = crate::kinds::vulns::Provider::Kev;
    let (feed_url, title, _) = provider.source().unwrap();
    let db = Database::open_in_memory().unwrap();
    db.insert_source(
        &NewSource {
            feed_url: feed_url.clone(),
            site_url: None,
            title,
            category_id: None,
            link_selector: None,
        },
        NOW,
    )
    .unwrap();
    assert!(!export_opml(&db).unwrap().contains("cisa.gov"));

    let backup = serde_json::to_vec(&build_backup(&db, NOW).unwrap()).unwrap();
    let mut restored = Database::open_in_memory().unwrap();
    apply_restore(&mut restored, &parse_backup(&backup).unwrap(), NOW).unwrap();
    let sources = restored.list_sources().unwrap();
    assert_eq!(
        (sources[0].kind.as_str(), &sources[0].feed_url),
        ("vuln", &feed_url)
    );
}

#[test]
fn les_produits_surveilles_passent_par_la_sauvegarde() {
    use crate::products::sbom::package;
    let mut db = Database::open_in_memory().unwrap();
    db.add_product("Home Assistant").unwrap();
    db.set_products_notify(false).unwrap();
    let packages = [package("pkg:cargo/tar@7.5.2").unwrap()]
        .into_iter()
        .collect();
    db.save_project("Tayori", &packages, NOW).unwrap();
    let mut backup = build_backup(&db, NOW).unwrap();
    // Un fichier modifié à la main ne fait rien entrer d'invalide.
    backup.products.push("x".repeat(500));
    backup.projects[0].packages.push(BackupPackage {
        ecosystem: "inconnu".to_owned(),
        name: "y".to_owned(),
        version: String::new(),
    });
    let bytes = serde_json::to_vec(&backup).unwrap();

    let mut restored = Database::open_in_memory().unwrap();
    for _ in 0..2 {
        apply_restore(&mut restored, &parse_backup(&bytes).unwrap(), NOW).unwrap();
        assert_eq!(restored.watchlist().unwrap(), db.watchlist().unwrap());
    }
}

// ---- Contenu des articles gardés ----

/// Contenu enregistré de l'article portant cet identifiant de flux.
fn content_of(db: &Database, guid: &str) -> Option<String> {
    let articles = db.saved_articles().unwrap();
    let a = articles.iter().find(|a| a.guid.as_deref() == Some(guid));
    db.article_content(a.unwrap().id).unwrap().unwrap().0
}

/// Une base avec ces articles gardés (identifiant, contenu).
fn kept(contents: &[(&str, &str)]) -> Database {
    let mut db = db();
    let s = source(&db, "https://exemple.fr/feed", "Exemple", None);
    let articles: Vec<_> = contents
        .iter()
        .map(|(guid, content)| NewArticle {
            content: Some((*content).to_owned()),
            ..article(guid)
        })
        .collect();
    db.insert_articles(s, &articles, NOW).unwrap();
    for id in 1..=i64::try_from(contents.len()).unwrap() {
        db.set_kept(id, true).unwrap();
    }
    db
}

#[test]
fn seuls_les_articles_gardes_emportent_leur_contenu() {
    let backup = build_backup(&filled(), NOW).unwrap();
    for a in &backup.articles {
        assert_eq!(a.content.is_some(), a.kept, "{}", a.title);
    }
    // Un contenu ajouté à la main sur un article seulement lu est ignoré.
    let mut backup = backup;
    let read = backup.articles.iter_mut().find(|a| !a.kept).unwrap();
    read.content = Some("<p>x</p>".to_owned());
    let guid = read.guid.clone().unwrap();
    let mut target = db();
    apply_restore(&mut target, &backup, NOW).unwrap();
    assert_eq!(content_of(&target, &guid), None);
}

#[test]
fn le_contenu_restaure_est_borne_comme_celui_d_un_flux() {
    use crate::feeds::MAX_CONTENT_BYTES;
    let mut backup = build_backup(&kept(&[("a", "x")]), NOW).unwrap();
    backup.articles[0].content = Some("é".repeat(MAX_CONTENT_BYTES));
    let mut target = db();
    apply_restore(&mut target, &backup, NOW).unwrap();
    assert_eq!(content_of(&target, "a").unwrap().len(), MAX_CONTENT_BYTES);
}

#[test]
fn une_sauvegarde_sans_contenu_reste_lisible() {
    let mut backup = build_backup(&kept(&[("a", "<p>x</p>")]), NOW).unwrap();
    backup.version = 2;
    backup.articles[0].content = None;
    let json = serde_json::to_string(&backup).unwrap();
    assert!(!json.contains("content"));
    let mut target = db();
    let result = apply_restore(&mut target, &parse_backup(json.as_bytes()).unwrap(), NOW).unwrap();
    assert_eq!(result.articles_restored, 1);
    assert_eq!(content_of(&target, "a"), None);
}

#[test]
fn les_contenus_s_arretent_avant_la_taille_maximale_du_fichier() {
    // Guillemets et sauts de ligne : le JSON est plus gros que le texte.
    let heavy = "\"\n".repeat(500);
    let db = kept(&[("vieux", &heavy), ("petit", "<p>x</p>"), ("recent", &heavy)]);
    let mut backup = build_backup(&db, NOW).unwrap();
    assert_eq!(backup.contents_left_out, 0);
    for a in &mut backup.articles {
        a.content = None;
    }
    let bare = serde_json::to_string_pretty(&backup).unwrap().len();
    let max = bare + 3000;
    super::backup::add_contents(&db, &mut backup, &[1, 2, 3], max).unwrap();
    let with: Vec<_> = backup
        .articles
        .iter()
        .map(|a| a.content.is_some())
        .collect();
    assert_eq!(with, [false, true, true], "les plus récents d'abord");
    assert_eq!(backup.contents_left_out, 1);
    let json = serde_json::to_string_pretty(&backup).unwrap();
    assert!(json.len() <= max);
    assert!(!json.contains("LeftOut"));
}

#[test]
fn les_rappels_de_l_agenda_sont_repris_sans_l_activer() {
    let mut from = Database::open_in_memory().unwrap();
    from.set_agenda_enabled(true).unwrap();
    let reminder = crate::db::Reminder {
        series_id: 42,
        title: "Une série".to_owned(),
    };
    from.add_reminder(&reminder, 0).unwrap();
    let mut backup = build_backup(&from, 0).unwrap();
    let written = serde_json::to_string(&backup).unwrap();
    assert!(parse_backup(written.as_bytes()).is_ok());
    for (series_id, title) in [(-1, "Faux"), (7, " "), (8, "<b>Gras</b>")] {
        backup.reminders.push(super::backup::BackupReminder {
            series_id,
            title: title.to_owned(),
        });
    }
    let mut to = Database::open_in_memory().unwrap();
    apply_restore(&mut to, &backup, 0).unwrap();
    let titles: Vec<String> = to
        .list_reminders()
        .unwrap()
        .into_iter()
        .map(|r| r.title)
        .collect();
    assert_eq!(titles, ["Gras", "Une série"]);
    assert!(!to.agenda_status().unwrap().enabled);
}

#[test]
fn l_apparence_est_reprise_meme_d_une_version_plus_recente() {
    use crate::db::{Appearance, ThemeMode};
    let from = Database::open_in_memory().unwrap();
    let sakura = Appearance::new("sakura", ThemeMode::Dark, true, 40);
    from.save_appearance(&sakura).unwrap();
    from.save_background(Some("data:image/jpeg;base64,SECRET"))
        .unwrap();
    let mut json = serde_json::to_value(build_backup(&from, 0).unwrap()).unwrap();
    assert!(!json.to_string().contains("SECRET"), "l'image reste ici");
    let restored = |json: &serde_json::Value| {
        let backup = parse_backup(json.to_string().as_bytes()).unwrap();
        let mut to = Database::open_in_memory().unwrap();
        to.save_appearance(&Appearance::new("ocean", ThemeMode::Light, false, 70))
            .unwrap();
        apply_restore(&mut to, &backup, 0).unwrap();
        to.appearance().unwrap()
    };
    assert_eq!(restored(&json), sakura);
    json["settings"]["appearance"]["mode"] = "aurore".into();
    json["settings"]["appearance"]["palette"] = "<b>".into();
    json["settings"]["appearance"]
        .as_object_mut()
        .unwrap()
        .remove("imageStrength");
    let unknown = Appearance::new("base", ThemeMode::System, true, 100);
    assert_eq!(restored(&json), unknown);
    // Une sauvegarde plus ancienne ne change pas l'apparence choisie ici.
    json["settings"]
        .as_object_mut()
        .unwrap()
        .remove("appearance");
    assert_eq!(restored(&json).palette, "ocean");
}

#[test]
fn les_regles_de_tri_sont_sauvegardees_avec_leur_source() {
    use crate::alerts::rules::Rule;
    let db = filled();
    let source = db.list_sources().unwrap()[0].clone();
    let rule = |word: &str| Rule {
        word: Some(word.to_owned()),
        keep: true,
        ..Rule::default()
    };
    let of_source = Rule {
        source_id: Some(source.id),
        ..rule("a")
    };
    let of_category = Rule {
        category_id: source.category_id,
        ..rule("b")
    };
    for r in [&of_source, &of_category, &rule("c")] {
        db.insert_rule(r).unwrap();
    }
    let mut backup = build_backup(&db, NOW).unwrap();
    // Écartées : source inconnue (la règle viserait tout), puis sans action.
    let mut lost = backup.rules[0].clone();
    lost.feed_url = Some("https://inconnue.fr/feed".to_owned());
    let mut idle = backup.rules[2].clone();
    idle.rule.keep = false;
    backup.rules.extend([lost, idle]);
    let json = serde_json::to_vec(&backup).unwrap();

    let mut target = db_empty();
    // Les numéros diffèrent d'une base à l'autre.
    target.insert_category("Autre", None).unwrap();
    for _ in 0..2 {
        apply_restore(&mut target, &parse_backup(&json).unwrap(), NOW).unwrap();
        let rules = target.list_rules().unwrap();
        assert_eq!(rules.len(), 3);
        let feed = target.source_id_by_feed_url(&source.feed_url).unwrap();
        assert_eq!(rules[0].source_id, feed);
        let category = target.get_category(rules[1].category_id.unwrap()).unwrap();
        let expected = db.get_category(source.category_id.unwrap()).unwrap();
        assert_eq!(category.unwrap().name, expected.unwrap().name);
    }

    let old = String::from_utf8(json)
        .unwrap()
        .replace(r#""rules":"#, r#""ignored":"#);
    assert!(parse_backup(old.as_bytes()).unwrap().rules.is_empty());
}

// --- Bornes des sauvegardes (TAY-48) ------------------------------------------

/// La sauvegarde de `filled`, avec `list` remplacée par `count` fois `item`.
fn with_list(list: &str, item: serde_json::Value, count: usize) -> Vec<u8> {
    let mut json = serde_json::to_value(build_backup(&filled(), NOW).unwrap()).unwrap();
    json[list] = serde_json::Value::Array(vec![item; count]);
    serde_json::to_vec(&json).unwrap()
}

#[test]
fn une_liste_trop_longue_fait_refuser_la_sauvegarde() {
    let source = serde_json::json!({ "feedUrl": "https://a.example.com/feed", "title": "A" });
    let lists = [
        ("sources", source, MAX_BACKUP_SOURCES),
        (
            "categories",
            serde_json::json!({ "name": "" }),
            MAX_BACKUP_CATEGORIES,
        ),
        (
            "products",
            serde_json::json!(""),
            crate::products::MAX_PRODUCTS,
        ),
        (
            "keywords",
            serde_json::json!({ "word": "x", "mode": "watch", "wholeWord": false, "notify": false }),
            crate::alerts::keywords::MAX_KEYWORDS,
        ),
    ];
    for (list, item, max) in lists {
        // À la borne, la sauvegarde est lue ; un élément de plus, elle est refusée.
        let at_limit = parse_backup(&with_list(list, item.clone(), max));
        assert!(at_limit.is_ok(), "{list} : {at_limit:?}");
        let error = parse_backup(&with_list(list, item, max + 1)).unwrap_err();
        assert_eq!(
            error,
            format!("sauvegarde refusée : liste trop longue ({max} éléments au plus)"),
            "{list}"
        );
    }
}

#[test]
fn les_dependances_d_un_projet_sauvegarde_sont_bornees() {
    use crate::products::MAX_PACKAGES_PER_PROJECT;
    let package = serde_json::json!({ "ecosystem": "npm", "name": "", "version": "" });
    let project = |count: usize| {
        serde_json::json!({
            "name": "app",
            "importedAt": NOW,
            "packages": vec![package.clone(); count],
        })
    };
    assert!(parse_backup(&with_list("projects", project(MAX_PACKAGES_PER_PROJECT), 1)).is_ok());
    let error = parse_backup(&with_list(
        "projects",
        project(MAX_PACKAGES_PER_PROJECT + 1),
        1,
    ))
    .unwrap_err();
    assert!(error.starts_with("sauvegarde refusée"), "{error}");
}

#[test]
fn les_articles_restaures_sont_bornes_par_source_les_gardes_d_abord() {
    use crate::db::MAX_ARTICLES_PER_SOURCE;
    let max = MAX_ARTICLES_PER_SOURCE as usize;
    let mut backup = build_backup(&filled(), NOW).unwrap();
    let feed = backup.sources[0].feed_url.clone();
    let article = |guid: String, kept: bool| BackupArticle {
        feed_url: feed.clone(),
        guid: Some(guid.clone()),
        url: None,
        title: guid,
        summary: None,
        published_at: None,
        received_at: NOW - 10,
        read: !kept,
        kept,
        content: kept.then(|| "<p>gardé</p>".to_owned()),
    };
    // Les gardés viennent en dernier : ils passent quand même.
    backup.articles = (0..max + 10)
        .map(|n| article(format!("lu{n}"), false))
        .chain((0..5).map(|n| article(format!("garde{n}"), true)))
        .collect();
    let mut target = db();
    let preview = preview_restore(&target, &backup).unwrap();
    assert_eq!(preview.kept_articles, 5);
    assert_eq!(preview.read_articles, max - 5);
    assert_eq!(preview.articles_left_out, 15);

    let result = apply_restore(&mut target, &backup, NOW).unwrap();
    assert_eq!(result.articles_restored, max);
    let saved = target.saved_articles().unwrap();
    assert_eq!(saved.iter().filter(|a| a.is_kept).count(), 5);
    assert_eq!(
        content_of(&target, "garde4").as_deref(),
        Some("<p>gardé</p>")
    );
}
