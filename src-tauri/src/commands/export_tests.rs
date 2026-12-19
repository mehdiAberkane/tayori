use super::export::*;
use crate::commands::articles::Scope;
use crate::db::{Database, NewArticle, NewSource};
use crate::markdown::Clock;

/// 17 décembre 2026, 12 h UTC.
const NOW: i64 = 1_797_508_800;

fn filter(scope: Scope) -> ExportFilter {
    ExportFilter {
        scope,
        unread_only: false,
        search: None,
        since: None,
        exploited_only: false,
        products_only: false,
        pending_only: false,
    }
}

fn source(db: &Database, title: &str, category_id: Option<i64>) -> i64 {
    let source = NewSource {
        feed_url: format!("https://{}.fr/feed", title.to_lowercase()),
        site_url: None,
        title: title.to_owned(),
        category_id,
        link_selector: None,
    };
    db.insert_source(&source, NOW).unwrap()
}

fn article(n: usize, title: &str) -> NewArticle {
    NewArticle {
        guid: Some(format!("g{n}")),
        url: Some(format!("https://exemple.fr/{n}")),
        title: title.to_owned(),
        summary: Some(format!("Résumé {n}")),
        published_at: Some(NOW - 86_400 - i64::try_from(n).unwrap()),
        ..NewArticle::default()
    }
}

/// Deux sources (une rangée en « Veille »), trois articles dont deux gardés.
fn db() -> Database {
    let mut db = Database::open_in_memory().unwrap();
    let veille = db.insert_category("Veille", None).unwrap();
    let a = source(&db, "Alpha", Some(veille));
    let b = source(&db, "Beta", None);
    let mut first = article(1, "Un <b>premier</b>");
    first.author = Some("Une Autrice".into());
    first.content = Some("<p>Texte <b>entier</b>.</p>".into());
    db.insert_articles(a, &[first, article(2, "Deuxième")], NOW)
        .unwrap();
    db.insert_articles(b, &[article(3, "Troisième")], NOW)
        .unwrap();
    for title in ["Un <b>premier</b>", "Troisième"] {
        db.set_kept(id(&db, title), true).unwrap();
    }
    db
}

fn id(db: &Database, title: &str) -> i64 {
    let all = db.list_articles(None, 600).unwrap();
    all.iter().find(|a| a.title == title).unwrap().id
}

#[test]
fn les_articles_gardes_s_exportent_par_categorie() {
    let (text, report) = selection(&db(), filter(Scope::Kept), Clock::new(NOW, 60)).unwrap();
    assert_eq!(
        text,
        "# À lire plus tard\n\n\
         2 articles · exporté le 17 décembre 2026\n\n\
         ## Veille\n\n\
         ### [Un \\<b\\>premier\\</b\\>](<https://exemple.fr/1>)\n\n\
         Alpha · Une Autrice · 16 décembre 2026\n\n\
         Résumé 1\n\n\
         ## Sans catégorie\n\n\
         ### [Troisième](<https://exemple.fr/3>)\n\n\
         Beta · 16 décembre 2026\n\n\
         Résumé 3\n"
    );
    assert_eq!(report.articles, 2);
    assert!(!report.truncated);
}

#[test]
fn l_export_suit_les_filtres_affiches() {
    let db = db();
    let clock = Clock::new(NOW, 0);
    let (text, report) = selection(
        &db,
        ExportFilter {
            search: Some("deuxieme".into()),
            ..filter(Scope::All)
        },
        clock,
    )
    .unwrap();
    assert_eq!(report.articles, 1);
    assert!(text.contains("recherche « deuxieme »"), "{text}");
    let source_id = db.list_sources().unwrap()[0].id;
    let (text, _) = selection(&db, filter(Scope::Source { id: source_id }), clock).unwrap();
    // Une seule source : pas de titre de catégorie.
    assert!(
        text.starts_with("# Alpha\n") && text.contains("\n## [Un "),
        "{text}"
    );
    let none = ExportFilter {
        since: Some(NOW),
        ..filter(Scope::Kept)
    };
    assert!(selection(&db, none, clock).is_err());
    let too_long = ExportFilter {
        search: Some("a".repeat(201)),
        ..filter(Scope::All)
    };
    assert!(selection(&db, too_long, clock).is_err());
}

#[test]
fn un_article_replie_n_est_exporte_que_s_il_est_garde() {
    let db = db();
    for word in ["deuxième", "troisième"] {
        db.insert_keyword(
            word,
            crate::alerts::keywords::KeywordMode::Mute,
            false,
            false,
        )
        .unwrap();
    }
    let (text, report) = selection(&db, filter(Scope::All), Clock::new(NOW, 0)).unwrap();
    assert_eq!(report.articles, 2);
    assert!(text.contains("Troisième") && !text.contains("Deuxième"));
}

#[test]
fn l_export_est_borne_et_le_dit() {
    let mut db = Database::open_in_memory().unwrap();
    let a = source(&db, "Alpha", None);
    let many: Vec<_> = (0..501)
        .map(|n| article(n, &format!("Article {n}")))
        .collect();
    db.insert_articles(a, &many, NOW).unwrap();
    let (text, report) = selection(&db, filter(Scope::All), Clock::new(NOW, 0)).unwrap();
    assert_eq!((report.articles, report.truncated), (500, true));
    assert!(text.contains("Seuls les 500 articles les plus récents"));
    assert!(text.contains("[Article 0]") && !text.contains("[Article 500]"));
}

#[test]
fn un_article_s_exporte_avec_son_contenu() {
    let db = db();
    let clock = Clock::new(NOW, 0);
    let (text, name) = single(&db, id(&db, "Un <b>premier</b>"), clock).unwrap();
    assert_eq!(
        text,
        "# Un \\<b\\>premier\\</b\\>\n\n\
         Alpha · Une Autrice · 16 décembre 2026\n\n\
         Article d'origine : <https://exemple.fr/1>\n\n\
         ---\n\n\
         Texte **entier**.\n"
    );
    assert_eq!(name, "tayori-un-b-premier-b.md");
    // Sans contenu dans le flux : le résumé.
    let (text, _) = single(&db, id(&db, "Deuxième"), clock).unwrap();
    assert!(text.ends_with("---\n\nRésumé 2\n"), "{text}");
    assert!(single(&db, 999, clock).is_err());
}
