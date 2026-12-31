use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

use rusqlite::Connection;

use super::articles::{dedup_key, sort_at};
use super::migrations::{self, MIGRATIONS};
use super::*;

const NOW: i64 = 1_765_000_000;

fn source(feed_url: &str) -> NewSource {
    NewSource {
        feed_url: feed_url.to_owned(),
        site_url: Some("https://exemple.fr".to_owned()),
        title: "Exemple".to_owned(),
        category_id: None,
        link_selector: None,
    }
}

fn article(guid: Option<&str>, url: Option<&str>, title: &str) -> NewArticle {
    NewArticle {
        guid: guid.map(str::to_owned),
        url: url.map(str::to_owned),
        title: title.to_owned(),
        ..NewArticle::default()
    }
}

fn table_names(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        // Tables internes de l'index FTS5 omises.
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table'
             AND name NOT LIKE 'articles_fts_%' ORDER BY name",
        )
        .unwrap();
    stmt.query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

// --- Création et migrations ---------------------------------------------

#[test]
fn une_base_neuve_est_creee_a_la_derniere_version() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sous-dossier").join(DB_FILE_NAME);

    let db = Database::open(&path).unwrap();

    assert!(path.exists(), "le fichier et son dossier sont créés");
    assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(
        table_names(&db.conn),
        [
            "affected_products",
            "article_contents",
            "article_cves",
            "article_summaries",
            "articles",
            "articles_fts",
            "categories",
            "digests",
            "exploited_cves",
            "highlights",
            "keywords",
            "purged_articles",
            "release_reminders",
            "releases",
            "rules",
            "saved_searches",
            "settings",
            "sources",
            "sync_items",
            "sync_marks",
            "sync_peers",
            "sync_touched",
            "watched_products",
            "watched_projects"
        ]
    );
    let journal: String = db
        .conn
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .unwrap();
    assert_eq!(journal, "wal");
}

#[test]
fn rouvrir_une_base_ne_rejoue_pas_les_migrations_et_garde_les_donnees() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(DB_FILE_NAME);
    let id = {
        let db = Database::open(&path).unwrap();
        db.insert_source(&source("https://exemple.fr/feed"), NOW)
            .unwrap()
    };

    let db = Database::open(&path).unwrap();

    assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(db.get_source(id).unwrap().unwrap().title, "Exemple");
}

#[test]
fn une_migration_fait_passer_la_base_a_la_version_suivante_sans_perte() {
    let mut conn = Connection::open_in_memory().unwrap();
    let v1 = "CREATE TABLE t (id INTEGER PRIMARY KEY, nom TEXT NOT NULL);";
    let v2 = "ALTER TABLE t ADD COLUMN note TEXT; UPDATE t SET note = 'migré';";

    migrations::migrate(&mut conn, &[v1]).unwrap();
    conn.execute("INSERT INTO t (nom) VALUES ('avant')", [])
        .unwrap();
    assert_eq!(migrations::current_version(&conn).unwrap(), 1);

    migrations::migrate(&mut conn, &[v1, v2]).unwrap();

    assert_eq!(migrations::current_version(&conn).unwrap(), 2);
    let (nom, note): (String, String) = conn
        .query_row("SELECT nom, note FROM t", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!((nom.as_str(), note.as_str()), ("avant", "migré"));
}

#[test]
fn une_migration_en_echec_ne_laisse_rien_a_moitie_fait() {
    let mut conn = Connection::open_in_memory().unwrap();
    let v1 = "CREATE TABLE t (id INTEGER PRIMARY KEY);";
    let v2_cassee = "CREATE TABLE u (id INTEGER); INSERT INTO table_inexistante VALUES (1);";
    migrations::migrate(&mut conn, &[v1]).unwrap();

    assert!(migrations::migrate(&mut conn, &[v1, v2_cassee]).is_err());

    assert_eq!(migrations::current_version(&conn).unwrap(), 1);
    assert_eq!(table_names(&conn), ["t"], "la table u a été annulée");
}

#[test]
fn une_base_plus_recente_que_l_application_est_refusee() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();

    let err = migrations::migrate(&mut conn, MIGRATIONS).unwrap_err();

    assert!(matches!(
        err,
        DbError::SchemaTooNew { found, supported }
            if found == SCHEMA_VERSION + 1 && supported == SCHEMA_VERSION
    ));
}

// --- Sources --------------------------------------------------------------

#[test]
fn une_source_est_enregistree_puis_relue() {
    let db = Database::open_in_memory().unwrap();
    let id = db
        .insert_source(&source("https://exemple.fr/feed"), NOW)
        .unwrap();

    let s = db.get_source(id).unwrap().unwrap();

    assert_eq!(s.feed_url, "https://exemple.fr/feed");
    assert_eq!(s.site_url.as_deref(), Some("https://exemple.fr"));
    assert_eq!(s.created_at, NOW);
    assert_eq!(s.last_fetched_at, None);
    assert_eq!(db.list_sources().unwrap(), vec![s]);
}

#[test]
fn deux_sources_ne_peuvent_pas_avoir_la_meme_adresse_de_flux() {
    let db = Database::open_in_memory().unwrap();
    db.insert_source(&source("https://exemple.fr/feed"), NOW)
        .unwrap();

    assert!(matches!(
        db.insert_source(&source("https://exemple.fr/feed"), NOW),
        Err(DbError::SourceAlreadyExists)
    ));
}

#[test]
fn une_categorie_inconnue_n_est_pas_prise_pour_un_doublon() {
    let db = Database::open_in_memory().unwrap();

    let err = db
        .insert_source(
            &NewSource {
                category_id: Some(42),
                link_selector: None,
                ..source("https://exemple.fr/feed")
            },
            NOW,
        )
        .unwrap_err();

    assert!(matches!(err, DbError::Sqlite(_)), "{err}");
}

#[test]
fn une_source_peut_etre_renommee() {
    let db = Database::open_in_memory().unwrap();
    let id = db
        .insert_source(&source("https://exemple.fr/feed"), NOW)
        .unwrap();

    assert!(db.rename_source(id, "Nouveau nom").unwrap());

    assert_eq!(db.get_source(id).unwrap().unwrap().title, "Nouveau nom");
    assert!(!db.rename_source(id + 1, "x").unwrap(), "source inconnue");
}

#[test]
fn le_passage_sur_une_source_note_la_date_et_l_erreur() {
    let db = Database::open_in_memory().unwrap();
    let id = db
        .insert_source(&source("https://exemple.fr/feed"), NOW)
        .unwrap();

    db.record_fetch(id, NOW + 10, Some("délai dépassé"))
        .unwrap();
    let s = db.get_source(id).unwrap().unwrap();
    assert_eq!(s.last_fetched_at, Some(NOW + 10));
    assert_eq!(s.last_error.as_deref(), Some("délai dépassé"));

    db.record_fetch(id, NOW + 20, None).unwrap();
    let s = db.get_source(id).unwrap().unwrap();
    assert_eq!(s.last_fetched_at, Some(NOW + 20));
    assert_eq!(s.last_error, None, "un passage réussi efface l'erreur");
}

#[test]
fn supprimer_une_source_supprime_ses_articles() {
    let mut db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let b = db.insert_source(&source("https://b.fr/feed"), NOW).unwrap();
    db.insert_articles(a, &[article(Some("1"), None, "A1")], NOW)
        .unwrap();
    db.insert_articles(b, &[article(Some("1"), None, "B1")], NOW)
        .unwrap();

    assert!(db.delete_source(a).unwrap());

    assert_eq!(db.count_articles(Some(a)).unwrap(), 0);
    assert_eq!(db.count_articles(None).unwrap(), 1);
    assert!(!db.delete_source(a).unwrap(), "déjà supprimée");
}

#[test]
fn supprimer_une_categorie_laisse_ses_sources_sans_categorie() {
    let db = Database::open_in_memory().unwrap();
    db.conn
        .execute("INSERT INTO categories (id, name) VALUES (1, 'IA')", [])
        .unwrap();
    let id = db
        .insert_source(
            &NewSource {
                category_id: Some(1),
                link_selector: None,
                ..source("https://exemple.fr/feed")
            },
            NOW,
        )
        .unwrap();

    db.conn
        .execute("DELETE FROM categories WHERE id = 1", [])
        .unwrap();

    assert_eq!(db.get_source(id).unwrap().unwrap().category_id, None);
}

// --- Articles et doublons -------------------------------------------------

#[test]
fn la_cle_reconnait_un_article_par_son_identifiant_puis_son_adresse() {
    assert_eq!(
        dedup_key(&article(Some(" abc "), Some("https://x.fr/1"), "t")).as_deref(),
        Some("guid:abc")
    );
    assert_eq!(
        dedup_key(&article(Some("  "), Some("https://x.fr/1"), "t")).as_deref(),
        Some("url:https://x.fr/1"),
        "un identifiant vide compte comme absent"
    );
    assert_eq!(dedup_key(&article(None, None, "t")), None);
    assert_ne!(
        dedup_key(&article(Some("https://x.fr/1"), None, "t")),
        dedup_key(&article(None, Some("https://x.fr/1"), "t")),
        "un guid et une adresse identiques ne se confondent pas"
    );
}

#[test]
fn une_seconde_recuperation_ne_cree_aucun_doublon() {
    let mut db = Database::open_in_memory().unwrap();
    let id = db
        .insert_source(&source("https://exemple.fr/feed"), NOW)
        .unwrap();
    let lot = vec![
        article(Some("g1"), Some("https://exemple.fr/1"), "Un"),
        article(None, Some("https://exemple.fr/2"), "Deux"),
        article(None, None, "Sans identité"),
    ];

    let premier = db.insert_articles(id, &lot, NOW).unwrap();
    let second = db.insert_articles(id, &lot, NOW + 60).unwrap();

    assert_eq!(
        premier,
        InsertReport {
            inserted: 2,
            already_known: 0,
            without_identity: 1,
            postponed: 0,
        }
    );
    assert_eq!(
        second,
        InsertReport {
            inserted: 0,
            already_known: 2,
            without_identity: 1,
            postponed: 0,
        }
    );
    assert_eq!(db.count_articles(Some(id)).unwrap(), 2);
}

#[test]
fn un_article_deja_connu_garde_son_etat_lu_et_garde() {
    let mut db = Database::open_in_memory().unwrap();
    let id = db
        .insert_source(&source("https://exemple.fr/feed"), NOW)
        .unwrap();
    let lot = [article(Some("g1"), None, "Un")];
    db.insert_articles(id, &lot, NOW).unwrap();
    let art = db.list_articles(Some(id), 10).unwrap().remove(0);
    db.set_read(art.id, true, NOW).unwrap();
    db.set_kept(art.id, true).unwrap();

    db.insert_articles(id, &lot, NOW + 60).unwrap();

    let art = db.list_articles(Some(id), 10).unwrap().remove(0);
    assert!(art.is_read && art.is_kept);
    assert_eq!(art.received_at, NOW, "la date de réception d'origine reste");
}

#[test]
fn le_meme_identifiant_dans_deux_sources_donne_deux_articles() {
    let mut db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let b = db.insert_source(&source("https://b.fr/feed"), NOW).unwrap();
    let lot = [article(Some("1"), None, "Même guid")];

    db.insert_articles(a, &lot, NOW).unwrap();
    db.insert_articles(b, &lot, NOW).unwrap();

    assert_eq!(db.count_articles(None).unwrap(), 2);
}

#[test]
fn les_articles_sont_listes_du_plus_recent_au_plus_ancien() {
    let mut db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let b = db.insert_source(&source("https://b.fr/feed"), NOW).unwrap();
    let dated = |guid: &str, at: Option<i64>| NewArticle {
        published_at: at,
        ..article(Some(guid), None, guid)
    };
    db.insert_articles(
        a,
        &[dated("ancien", Some(NOW - 300)), dated("sans-date", None)],
        NOW,
    )
    .unwrap();
    db.insert_articles(b, &[dated("recent", Some(NOW - 100))], NOW)
        .unwrap();

    let titres = |list: Vec<Article>| list.into_iter().map(|a| a.title).collect::<Vec<_>>();
    assert_eq!(
        titres(db.list_articles(None, 10).unwrap()),
        ["sans-date", "recent", "ancien"]
    );
    assert_eq!(
        titres(db.list_articles(Some(a), 10).unwrap()),
        ["sans-date", "ancien"]
    );
    assert_eq!(titres(db.list_articles(None, 1).unwrap()), ["sans-date"]);
}

#[test]
fn une_date_de_publication_future_est_ramenee_a_la_date_de_reception() {
    assert_eq!(sort_at(Some(NOW + 86_400), NOW), NOW);
    assert_eq!(sort_at(Some(NOW - 5), NOW), NOW - 5);
    assert_eq!(sort_at(None, NOW), NOW);
}

#[test]
fn les_listes_d_articles_utilisent_leurs_index() {
    let db = Database::open_in_memory().unwrap();
    let plan = |sql: &str| -> String {
        let mut stmt = db
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap();
        stmt.query_map([], |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
            .join(" | ")
    };

    let tous = plan("SELECT id FROM articles ORDER BY sort_at DESC, id DESC LIMIT 50");
    let une =
        plan("SELECT id FROM articles WHERE source_id = 1 ORDER BY sort_at DESC, id DESC LIMIT 50");

    assert!(tous.contains("idx_articles_sort"), "{tous}");
    assert!(une.contains("idx_articles_source_sort"), "{une}");
    assert!(!tous.contains("TEMP B-TREE") && !une.contains("TEMP B-TREE"));
}

#[test]
fn les_textes_pieges_sont_stockes_tels_quels_sans_etre_interpretes() {
    let mut db = Database::open_in_memory().unwrap();
    let id = db
        .insert_source(&source("https://exemple.fr/feed"), NOW)
        .unwrap();
    let piege = "'); DROP TABLE articles; --";

    db.insert_articles(id, &[article(Some(piege), None, piege)], NOW)
        .unwrap();

    let art = db.list_articles(None, 1).unwrap().remove(0);
    assert_eq!(art.title, piege);
    assert_eq!(art.guid.as_deref(), Some(piege));
    assert_eq!(
        table_names(&db.conn),
        [
            "affected_products",
            "article_contents",
            "article_cves",
            "article_summaries",
            "articles",
            "articles_fts",
            "categories",
            "digests",
            "exploited_cves",
            "highlights",
            "keywords",
            "purged_articles",
            "release_reminders",
            "releases",
            "rules",
            "saved_searches",
            "settings",
            "sources",
            "sync_items",
            "sync_marks",
            "sync_peers",
            "sync_touched",
            "watched_products",
            "watched_projects"
        ]
    );
}

// --- Fermeture brutale ----------------------------------------------------

const CRASH_ENV: &str = "TAYORI_TEST_CRASH_DB";

/// Lancé seulement par le test ci-dessous, dans un processus à part : écrit
/// dans une transaction puis coupe le processus sans la valider.
#[test]
#[ignore = "lancé par la_base_survit_a_une_coupure_pendant_une_ecriture"]
fn aide_coupure_pendant_une_ecriture() {
    let Ok(path) = std::env::var(CRASH_ENV) else {
        return;
    };
    let mut db = Database::open(Path::new(&path)).unwrap();
    let tx = db.conn.transaction().unwrap();
    for i in 0..5_000 {
        tx.execute(
            "INSERT INTO articles (source_id, dedup_key, title, received_at, sort_at)
             VALUES (1, ?1, 'coupé', 0, 0)",
            [format!("guid:coupe-{i}")],
        )
        .unwrap();
    }
    // Repère lu par le test parent : les écritures ont bien eu lieu.
    println!("{CRASH_MARKER}");
    std::process::abort();
}

const CRASH_MARKER: &str = "ECRITURES-FAITES-AVANT-COUPURE";

#[test]
fn la_base_survit_a_une_coupure_pendant_une_ecriture() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(DB_FILE_NAME);
    {
        let mut db = Database::open(&path).unwrap();
        let id = db
            .insert_source(&source("https://exemple.fr/feed"), NOW)
            .unwrap();
        assert_eq!(id, 1);
        db.insert_articles(id, &[article(Some("avant"), None, "Avant")], NOW)
            .unwrap();
    }

    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "db::tests::aide_coupure_pendant_une_ecriture",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env(CRASH_ENV, &path)
        .output()
        .unwrap();
    assert!(
        !output.status.success(),
        "le processus d'aide doit être coupé"
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains(CRASH_MARKER),
        "le processus d'aide doit avoir écrit avant d'être coupé"
    );

    let db = Database::open(&path).unwrap();
    let integrity: String = db
        .conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
    assert_eq!(
        db.count_articles(None).unwrap(),
        1,
        "rien de la transaction interrompue n'a été gardé"
    );
}

// --- Fil de lecture : pages, non lus, marquage -------------------------------

/// `n` articles numérotés, un par seconde, le plus récent ayant le plus grand numéro.
fn remplir(db: &mut Database, source_id: i64, n: usize) {
    let articles: Vec<NewArticle> = (0..n)
        .map(|i| NewArticle {
            guid: Some(format!("{source_id}-{i}")),
            title: format!("article {i}"),
            published_at: Some(NOW - 100_000 + i as i64),
            ..NewArticle::default()
        })
        .collect();
    db.insert_articles(source_id, &articles, NOW).unwrap();
}

#[test]
fn les_pages_parcourent_dix_mille_articles_sans_trou_ni_doublon() {
    let mut db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let b = db.insert_source(&source("https://b.fr/feed"), NOW).unwrap();
    remplir(&mut db, a, 6_000);
    remplir(&mut db, b, 4_000);

    let mut vus = std::collections::HashSet::new();
    let mut before = None;
    let mut precedent = (i64::MAX, i64::MAX);
    let debut = std::time::Instant::now();
    loop {
        let page = db
            .list_articles_page(&ArticleQuery {
                before,
                limit: 200,
                ..ArticleQuery::default()
            })
            .unwrap();
        let Some(last) = page.last() else { break };
        for art in &page {
            assert!((art.sort_at, art.id) < precedent, "ordre décroissant");
            precedent = (art.sort_at, art.id);
            assert!(vus.insert(art.id), "doublon {}", art.id);
        }
        before = Some((last.sort_at, last.id));
    }
    assert_eq!(vus.len(), 10_000);
    assert!(
        debut.elapsed() < std::time::Duration::from_secs(5),
        "50 pages en {:?}",
        debut.elapsed()
    );
}

#[test]
fn une_page_filtre_par_source_et_par_non_lus() {
    let mut db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let b = db.insert_source(&source("https://b.fr/feed"), NOW).unwrap();
    remplir(&mut db, a, 5);
    remplir(&mut db, b, 3);
    let premier = db.list_articles(Some(a), 1).unwrap().remove(0);
    db.set_read(premier.id, true, NOW).unwrap();

    let page = |source_id: Option<i64>, unread_only| {
        db.list_articles_page(&ArticleQuery {
            scope: source_id.map_or(ArticleScope::All, ArticleScope::Source),
            unread_only,
            limit: 100,
            ..ArticleQuery::default()
        })
        .unwrap()
    };
    assert_eq!(page(Some(a), false).len(), 5);
    assert_eq!(page(Some(a), true).len(), 4);
    assert!(page(Some(a), true).iter().all(|x| !x.is_read));
    assert_eq!(page(None, true).len(), 7);
    assert!(page(Some(b), false).iter().all(|x| x.source_id == b));
}

#[test]
fn les_non_lus_sont_comptes_par_source() {
    let mut db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let b = db.insert_source(&source("https://b.fr/feed"), NOW).unwrap();
    let c = db.insert_source(&source("https://c.fr/feed"), NOW).unwrap();
    remplir(&mut db, a, 4);
    remplir(&mut db, b, 2);
    let _ = c;
    let un = db.list_articles(Some(b), 1).unwrap().remove(0);
    db.set_read(un.id, true, NOW).unwrap();

    let counts = db.unread_counts().unwrap();
    assert_eq!(counts.total, 5);
    assert_eq!(
        counts.by_source,
        [
            UnreadCount {
                source_id: a,
                count: 4
            },
            UnreadCount {
                source_id: b,
                count: 1
            },
        ]
    );
}

#[test]
fn tout_marquer_comme_lu_respecte_la_source_et_les_arrivees_recentes() {
    let mut db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let b = db.insert_source(&source("https://b.fr/feed"), NOW).unwrap();
    remplir(&mut db, a, 3);
    remplir(&mut db, b, 2);
    // Un article arrivé après l'affichage de la liste n'est pas marqué.
    db.insert_articles(a, &[article(Some("tardif"), None, "tardif")], NOW + 60)
        .unwrap();

    assert_eq!(
        db.mark_all_read(&ArticleFilter::scope(ArticleScope::Source(a)), NOW)
            .unwrap(),
        3
    );
    let counts = db.unread_counts().unwrap();
    assert_eq!(counts.total, 3, "b intact, l'article tardif reste non lu");

    assert_eq!(
        db.mark_all_read(&ArticleFilter::scope(ArticleScope::All), NOW + 60)
            .unwrap(),
        3
    );
    assert_eq!(db.unread_counts().unwrap().total, 0);
}

#[test]
fn l_adresse_d_un_article_est_relue() {
    let mut db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    db.insert_articles(
        a,
        &[
            article(None, Some("https://a.fr/1"), "avec"),
            article(Some("x"), None, "sans"),
        ],
        NOW,
    )
    .unwrap();
    let arts = db.list_articles(Some(a), 10).unwrap();
    let avec = arts.iter().find(|x| x.title == "avec").unwrap();
    let sans = arts.iter().find(|x| x.title == "sans").unwrap();
    assert_eq!(
        db.article_url(avec.id).unwrap(),
        Some(Some("https://a.fr/1".into()))
    );
    assert_eq!(db.article_url(sans.id).unwrap(), Some(None));
    assert_eq!(db.article_url(9999).unwrap(), None);
}

#[test]
fn les_pages_et_les_compteurs_utilisent_leurs_index() {
    let db = Database::open_in_memory().unwrap();
    let plan = |sql: &str| -> String {
        let mut stmt = db
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap();
        stmt.query_map([], |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
            .join(" | ")
    };
    let page = plan(
        "SELECT id FROM articles WHERE (sort_at, id) < (5, 5) AND (0 = 0 OR is_read = 0)
         ORDER BY sort_at DESC, id DESC LIMIT 50",
    );
    let compte =
        plan("SELECT source_id, COUNT(*) FROM articles WHERE is_read = 0 GROUP BY source_id");
    assert!(page.contains("idx_articles_sort"), "{page}");
    assert!(!page.contains("TEMP B-TREE"), "{page}");
    assert!(compte.contains("idx_articles_unread"), "{compte}");
}

// --- Catégories -----------------------------------------------------------

#[test]
fn une_categorie_est_creee_renommee_coloree_puis_listee() {
    let db = Database::open_in_memory().unwrap();
    let ia = db.insert_category("IA", Some("#3a86ff")).unwrap();
    let anime = db.insert_category("Anime", None).unwrap();

    assert!(db.rename_category(ia, "Intelligence artificielle").unwrap());
    assert!(db.set_category_color(anime, Some("#ff006e")).unwrap());
    assert!(!db.rename_category(999, "x").unwrap());

    let noms: Vec<_> = db
        .list_categories()
        .unwrap()
        .into_iter()
        .map(|c| (c.name, c.color))
        .collect();
    assert_eq!(
        noms,
        [
            ("Anime".to_owned(), Some("#ff006e".to_owned())),
            (
                "Intelligence artificielle".to_owned(),
                Some("#3a86ff".to_owned())
            ),
        ]
    );
}

#[test]
fn deux_categories_ne_peuvent_pas_avoir_le_meme_nom() {
    let db = Database::open_in_memory().unwrap();
    let ia = db.insert_category("IA", None).unwrap();
    let secu = db.insert_category("Sécurité", None).unwrap();
    assert!(matches!(
        db.insert_category("ia", None),
        Err(DbError::CategoryAlreadyExists)
    ));
    assert!(matches!(
        db.rename_category(secu, "Ia"),
        Err(DbError::CategoryAlreadyExists)
    ));
    let _ = ia;
}

#[test]
fn une_categorie_supprimee_garde_ses_sources_et_leurs_articles() {
    let mut db = Database::open_in_memory().unwrap();
    let ia = db.insert_category("IA", None).unwrap();
    let secu = db.insert_category("Sécurité", None).unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let b = db.insert_source(&source("https://b.fr/feed"), NOW).unwrap();
    let c = db.insert_source(&source("https://c.fr/feed"), NOW).unwrap();
    db.set_source_category(a, Some(ia)).unwrap();
    db.set_source_category(b, Some(ia)).unwrap();
    db.set_source_category(c, Some(secu)).unwrap();
    remplir(&mut db, a, 3);
    remplir(&mut db, b, 2);

    assert!(db.delete_category(ia).unwrap());

    let sources = db.list_sources().unwrap();
    assert_eq!(sources.len(), 3, "aucune source supprimée");
    let cat = |id| sources.iter().find(|s| s.id == id).unwrap().category_id;
    assert_eq!(cat(a), None);
    assert_eq!(cat(b), None);
    assert_eq!(cat(c), Some(secu), "les autres catégories ne bougent pas");
    assert_eq!(db.count_articles(None).unwrap(), 5, "les articles restent");
    assert_eq!(db.unread_counts().unwrap().total, 5);
    assert!(!db.delete_category(ia).unwrap(), "déjà supprimée");
}

#[test]
fn une_source_change_de_categorie_et_une_categorie_inconnue_est_refusee() {
    let db = Database::open_in_memory().unwrap();
    let ia = db.insert_category("IA", None).unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    assert!(db.set_source_category(a, Some(ia)).unwrap());
    assert_eq!(db.get_source(a).unwrap().unwrap().category_id, Some(ia));
    assert!(db.set_source_category(a, None).unwrap());
    assert_eq!(db.get_source(a).unwrap().unwrap().category_id, None);
    assert!(db.set_source_category(a, Some(999)).is_err());
    assert!(!db.set_source_category(999, None).unwrap());
}

#[test]
fn le_fil_d_une_categorie_ne_montre_que_ses_sources() {
    let mut db = Database::open_in_memory().unwrap();
    let ia = db.insert_category("IA", None).unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let b = db.insert_source(&source("https://b.fr/feed"), NOW).unwrap();
    let c = db.insert_source(&source("https://c.fr/feed"), NOW).unwrap();
    db.set_source_category(a, Some(ia)).unwrap();
    db.set_source_category(b, Some(ia)).unwrap();
    remplir(&mut db, a, 3);
    remplir(&mut db, b, 2);
    remplir(&mut db, c, 4);

    let page = |scope: ArticleScope| {
        db.list_articles_page(&ArticleQuery {
            scope,
            limit: 100,
            ..ArticleQuery::default()
        })
        .unwrap()
    };
    let ia_page = page(ArticleScope::Category(Some(ia)));
    assert_eq!(ia_page.len(), 5);
    assert!(ia_page.iter().all(|x| x.source_id == a || x.source_id == b));
    let sans = page(ArticleScope::Category(None));
    assert_eq!(sans.len(), 4);
    assert!(sans.iter().all(|x| x.source_id == c));

    assert_eq!(
        db.mark_all_read(&ArticleFilter::scope(ArticleScope::Category(Some(ia))), NOW)
            .unwrap(),
        5
    );
    assert_eq!(
        db.unread_counts().unwrap().total,
        4,
        "« Sans catégorie » intact"
    );
}

// --- Recherche et « à lire plus tard » --------------------------------------

fn cherche(db: &Database, search: &str) -> Vec<String> {
    let mut titres: Vec<String> = db
        .list_articles_page(&ArticleQuery {
            search: Some(search.to_owned()),
            limit: 100,
            ..ArticleQuery::default()
        })
        .unwrap()
        .into_iter()
        .map(|a| a.title)
        .collect();
    titres.sort();
    titres
}

fn base_de_recherche() -> (Database, i64, i64) {
    let mut db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let b = db.insert_source(&source("https://b.fr/feed"), NOW).unwrap();
    let art = |guid: &str, title: &str, summary: &str, content: &str| NewArticle {
        guid: Some(guid.to_owned()),
        title: title.to_owned(),
        summary: (!summary.is_empty()).then(|| summary.to_owned()),
        content: (!content.is_empty()).then(|| content.to_owned()),
        ..NewArticle::default()
    };
    db.insert_articles(
        a,
        &[
            art("1", "Sécurité des réseaux", "Un pare-feu bien réglé", ""),
            art(
                "2",
                "Nouvel anime de l'été",
                "",
                "<p>Le <b>studio</b> annonce une série</p>",
            ),
            art(
                "3",
                "Rust 2.0",
                "Le langage évolue",
                "<script>secretscript</script>",
            ),
        ],
        NOW,
    )
    .unwrap();
    db.insert_articles(
        b,
        &[art(
            "4",
            "IA générative et sécurité",
            "Modèles et risques",
            "",
        )],
        NOW,
    )
    .unwrap();
    (db, a, b)
}

#[test]
fn la_recherche_ignore_les_accents_et_la_casse() {
    let (db, ..) = base_de_recherche();
    let attendu = ["IA générative et sécurité", "Sécurité des réseaux"];
    assert_eq!(cherche(&db, "securite"), attendu);
    assert_eq!(cherche(&db, "SÉCURITÉ"), attendu);
    assert_eq!(cherche(&db, "Sécu"), attendu, "début de mot");
}

#[test]
fn un_mot_court_est_cherche_entier() {
    let (db, ..) = base_de_recherche();
    // « IA » est un mot de l'article 4 ; « i » n'est le début que d'autres mots.
    assert_eq!(cherche(&db, "ia"), ["IA générative et sécurité"]);
    assert!(
        cherche(&db, "i").is_empty(),
        "pas de début de mot sous trois lettres"
    );
    assert_eq!(cherche(&db, "gén"), ["IA générative et sécurité"]);
}

#[test]
fn la_recherche_porte_sur_le_titre_le_resume_et_le_contenu_en_texte() {
    let (db, ..) = base_de_recherche();
    assert_eq!(cherche(&db, "pare-feu"), ["Sécurité des réseaux"]);
    assert_eq!(cherche(&db, "studio"), ["Nouvel anime de l'été"]);
    assert!(
        cherche(&db, "secretscript").is_empty(),
        "le texte des scripts n'est pas indexé"
    );
}

#[test]
fn plusieurs_mots_doivent_tous_etre_presents() {
    let (db, ..) = base_de_recherche();
    assert_eq!(
        cherche(&db, "sécurité modèles"),
        ["IA générative et sécurité"]
    );
    assert!(cherche(&db, "sécurité anime").is_empty());
}

#[test]
fn la_syntaxe_fts_saisie_ne_provoque_aucune_erreur() {
    let (db, ..) = base_de_recherche();
    for saisie in [
        "\"",
        "\"sécurité",
        "sécurité\"",
        "*",
        "sécu*",
        "NEAR(sécurité réseaux)",
        "sécurité AND",
        "OR",
        "NOT rust",
        "-rust",
        "title:rust",
        "^rust",
        "(",
        ")))",
        "{rust}",
        "rust + 2.0",
        "'; DROP TABLE articles; --",
        "\0",
        "🦀",
        "   ",
    ] {
        let r = db.list_articles_page(&ArticleQuery {
            search: Some(saisie.to_owned()),
            limit: 10,
            ..ArticleQuery::default()
        });
        assert!(r.is_ok(), "{saisie:?} : {r:?}");
    }
    // « title:rust » : « title » est un mot ordinaire, absent des articles.
    assert!(cherche(&db, "title:rust").is_empty());
    assert_eq!(db.count_articles(None).unwrap(), 4, "la base est intacte");
}

#[test]
fn la_requete_fts_ne_garde_que_des_mots_entre_guillemets() {
    assert_eq!(
        fts_query("sécurité réseau").as_deref(),
        Some("\"sécurité\"* \"réseau\"*")
    );
    assert_eq!(
        fts_query("a\"b NEAR(c)").as_deref(),
        Some("\"a\" \"b\" \"NEAR\"* \"c\"")
    );
    // Sous trois caractères, le mot est cherché entier (TAY-56).
    assert_eq!(
        fts_query("5G ia été").as_deref(),
        Some("\"5G\" \"ia\" \"été\"*")
    );
    assert_eq!(fts_query("*** ---"), None);
    assert_eq!(
        fts_query(&"mot ".repeat(100)).unwrap().matches('"').count(),
        32
    );
}

#[test]
fn les_filtres_se_combinent_avec_la_recherche() {
    let (db, a, b) = base_de_recherche();
    let page = |q: ArticleQuery| -> Vec<String> {
        db.list_articles_page(&ArticleQuery { limit: 100, ..q })
            .unwrap()
            .into_iter()
            .map(|x| x.title)
            .collect()
    };
    let secu = Some("sécurité".to_owned());
    assert_eq!(
        page(ArticleQuery {
            scope: ArticleScope::Source(b),
            search: secu.clone(),
            ..ArticleQuery::default()
        }),
        ["IA générative et sécurité"]
    );
    let lu = db
        .list_articles(Some(a), 10)
        .unwrap()
        .into_iter()
        .find(|x| x.title == "Sécurité des réseaux")
        .unwrap();
    db.set_read(lu.id, true, NOW).unwrap();
    assert_eq!(
        page(ArticleQuery {
            unread_only: true,
            search: secu.clone(),
            ..ArticleQuery::default()
        }),
        ["IA générative et sécurité"]
    );
    assert!(
        page(ArticleQuery {
            since: Some(NOW + 1),
            search: secu,
            ..ArticleQuery::default()
        })
        .is_empty(),
        "période"
    );
}

#[test]
fn les_articles_gardes_ont_leur_vue_et_leur_compteur() {
    let (db, a, _) = base_de_recherche();
    let arts = db.list_articles(Some(a), 10).unwrap();
    db.set_kept(arts[0].id, true).unwrap();
    db.set_kept(arts[1].id, true).unwrap();
    db.set_kept(arts[1].id, false).unwrap();
    let gardes = db
        .list_articles_page(&ArticleQuery {
            scope: ArticleScope::Kept,
            limit: 10,
            ..ArticleQuery::default()
        })
        .unwrap();
    assert_eq!(gardes.len(), 1);
    assert_eq!(gardes[0].id, arts[0].id);
    assert_eq!(db.unread_counts().unwrap().kept, 1);
}

#[test]
fn un_article_supprime_sort_de_l_index() {
    let (db, a, _) = base_de_recherche();
    assert!(!cherche(&db, "rust").is_empty());
    db.delete_source(a).unwrap();
    assert!(cherche(&db, "rust").is_empty());
    assert_eq!(cherche(&db, "modeles"), ["IA générative et sécurité"]);
}

#[test]
fn la_recherche_repond_vite_sur_cinquante_mille_articles() {
    let mut db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let mots = [
        "rust",
        "sécurité",
        "anime",
        "réseau",
        "modèle",
        "linux",
        "noyau",
        "manga",
    ];
    let articles: Vec<NewArticle> = (0..50_000)
        .map(|i| NewArticle {
            guid: Some(i.to_string()),
            title: format!("Article {i} sur {} et {}", mots[i % 8], mots[(i / 8) % 8]),
            summary: Some(format!(
                "Résumé numéro {i} à propos de {}",
                mots[(i / 3) % 8]
            )),
            published_at: Some(NOW - i as i64),
            ..NewArticle::default()
        })
        .collect();
    db.insert_articles(a, &articles, NOW).unwrap();

    let debut = std::time::Instant::now();
    for recherche in [
        "rust",
        "securite noyau",
        "manga",
        "article 4999",
        "introuvable",
    ] {
        db.list_articles_page(&ArticleQuery {
            search: Some(recherche.to_owned()),
            limit: 200,
            ..ArticleQuery::default()
        })
        .unwrap();
    }
    let duree = debut.elapsed();
    // Cinq recherches, en version de débogage : bien moins d'une seconde attendue.
    assert!(duree < std::time::Duration::from_secs(2), "{duree:?}");
}

#[test]
fn une_page_suivie_garde_son_type_et_son_selecteur() {
    let db = Database::open_in_memory().unwrap();
    let flux = db
        .insert_source(&source("https://exemple.fr/feed"), NOW)
        .unwrap();
    let page = db
        .insert_source(
            &NewSource {
                link_selector: Some(".liste a".to_owned()),
                ..source("https://exemple.fr/actus")
            },
            NOW,
        )
        .unwrap();

    let flux = db.get_source(flux).unwrap().unwrap();
    assert_eq!(
        (flux.kind.as_str(), flux.link_selector.as_deref()),
        ("feed", None)
    );
    let page_source = db.get_source(page).unwrap().unwrap();
    assert_eq!(page_source.kind, "page");
    assert_eq!(page_source.link_selector.as_deref(), Some(".liste a"));
    let state = db.fetch_state(page).unwrap().unwrap();
    assert_eq!(
        (state.kind.as_str(), state.link_selector.as_deref()),
        ("page", Some(".liste a"))
    );
    let minimums: Vec<u32> = db
        .schedule_states()
        .unwrap()
        .iter()
        .map(|s| s.min_interval_minutes)
        .collect();
    assert_eq!(minimums, [5, crate::kinds::PAGE_MIN_INTERVAL_MINUTES]);
}

#[test]
fn la_base_refuse_un_type_de_source_inconnu() {
    let db = Database::open_in_memory().unwrap();
    let id = db
        .insert_source(&source("https://exemple.fr/feed"), NOW)
        .unwrap();
    let err = db
        .conn
        .execute("UPDATE sources SET kind = 'autre' WHERE id = ?1", [id])
        .unwrap_err();
    assert!(err.to_string().contains("CHECK"), "{err}");
}

#[test]
fn tout_marquer_comme_lu_ne_touche_que_les_resultats_de_la_recherche() {
    let (db, a, _) = base_de_recherche();
    let filter = |search| ArticleFilter {
        exploited_only: false,
        products_only: false,
        pending_only: false,
        scope: ArticleScope::All,
        search: Some(search),
        since: None,
    };

    assert_eq!(db.mark_all_read(&filter("securite"), NOW).unwrap(), 2);
    // Les articles hors résultat restent non lus.
    let non_lus: Vec<String> = db
        .list_articles_page(&ArticleQuery {
            unread_only: true,
            limit: 100,
            ..ArticleQuery::default()
        })
        .unwrap()
        .into_iter()
        .map(|art| art.title)
        .collect();
    assert_eq!(non_lus.len(), 2, "{non_lus:?}");
    assert!(non_lus.iter().all(|t| !t.contains("curité")), "{non_lus:?}");

    // Une recherche qui ne peut rien trouver ne marque rien ; une recherche
    // vide vaut le périmètre entier (ici, la source a).
    assert_eq!(db.mark_all_read(&filter("!!!"), NOW).unwrap(), 0);
    let source_a = ArticleFilter {
        exploited_only: false,
        products_only: false,
        pending_only: false,
        scope: ArticleScope::Source(a),
        search: Some("  "),
        since: None,
    };
    assert!(db.mark_all_read(&source_a, NOW).unwrap() > 0);
}

#[test]
fn tout_marquer_comme_lu_respecte_la_periode() {
    let mut db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let dated = |guid: &str, at: i64| NewArticle {
        guid: Some(guid.to_owned()),
        title: guid.to_owned(),
        published_at: Some(at),
        ..NewArticle::default()
    };
    db.insert_articles(
        a,
        &[
            dated("ancien", NOW - 10 * 86400),
            dated("recent", NOW - 3600),
        ],
        NOW,
    )
    .unwrap();
    let last_day = ArticleFilter {
        exploited_only: false,
        products_only: false,
        pending_only: false,
        scope: ArticleScope::All,
        search: None,
        since: Some(NOW - 86400),
    };
    assert_eq!(db.mark_all_read(&last_day, NOW).unwrap(), 1);
    assert_eq!(
        db.unread_counts().unwrap().total,
        1,
        "l'ancien reste non lu"
    );
}

#[test]
fn les_images_ne_se_chargent_plus_d_office_apres_la_version_8() {
    for stored in ["1", "0"] {
        let mut conn = Connection::open_in_memory().unwrap();
        migrations::migrate(&mut conn, &MIGRATIONS[..7]).unwrap();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('load_images', ?1), ('keep_read_days', '7')",
            [stored],
        )
        .unwrap();
        migrations::migrate(&mut conn, MIGRATIONS).unwrap();
        let settings = Database { conn }.settings().unwrap();
        assert!(!settings.load_images, "{stored}");
        assert_eq!(settings.keep_read_days, 7, "les autres réglages restent");
    }
}

// --- Base bornée --------------------------------------------------------------

#[test]
fn le_plafond_par_source_garde_les_plus_recents_et_les_gardes() {
    let cap = MAX_ARTICLES_PER_SOURCE as usize;
    let mut db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let b = db.insert_source(&source("https://b.fr/feed"), NOW).unwrap();
    remplir(&mut db, a, cap + 10);
    remplir(&mut db, b, 5);
    // `remplir` numérote du plus ancien (0) au plus récent.
    let oldest: i64 = db
        .conn
        .query_row(
            "SELECT id FROM articles WHERE source_id = ?1 ORDER BY sort_at LIMIT 1",
            [a],
            |r| r.get(0),
        )
        .unwrap();
    db.set_kept(oldest, true).unwrap();

    assert_eq!(db.trim_source(a, NOW).unwrap(), 9);
    assert_eq!(db.count_articles(Some(a)).unwrap(), cap as u64 + 1);
    assert_eq!(db.count_articles(Some(b)).unwrap(), 5);
    assert!(db.get_article(oldest).unwrap().is_some(), "gardé");
    assert_eq!(db.trim_source(a, NOW).unwrap(), 0);

    // Encore dans le flux, les supprimés ne reviennent pas.
    remplir(&mut db, a, cap + 10);
    assert_eq!(db.count_articles(Some(a)).unwrap(), cap as u64 + 1);
}

#[test]
fn les_traces_d_articles_supprimes_sont_bornees_et_les_plus_recentes_restent() {
    let mut db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    for i in 0..i64::from(MAX_PURGED_PER_SOURCE) + 50 {
        db.conn
            .execute(
                "INSERT INTO purged_articles VALUES (?1, ?2, ?3)",
                rusqlite::params![a, format!("guid:{i}"), NOW + i],
            )
            .unwrap();
    }
    db.purge_articles(&PurgeLimits::default(), NOW).unwrap();
    let (n, oldest): (i64, i64) = db
        .conn
        .query_row(
            "SELECT count(*), min(purged_at) FROM purged_articles",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(n, i64::from(MAX_PURGED_PER_SOURCE));
    assert_eq!(oldest, NOW + 50);
}

#[test]
fn un_identifiant_demesure_n_est_pas_enregistre() {
    let long = "x".repeat(super::articles::MAX_IDENTITY_BYTES + 1);
    let url = "https://a.fr/1";
    assert_eq!(
        dedup_key(&article(Some(&long), Some(url), "t")).as_deref(),
        Some("url:https://a.fr/1")
    );
    assert_eq!(dedup_key(&article(Some(&long), Some(&long), "t")), None);

    let mut db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    db.insert_articles(a, &[article(Some(&long), Some(url), "t")], NOW)
        .unwrap();
    assert_eq!(db.list_articles(None, 1).unwrap()[0].guid, None);
}

#[test]
fn la_purge_se_sert_de_son_index() {
    let db = Database::open_in_memory().unwrap();
    let plan: String = db
        .conn
        .query_row(
            "EXPLAIN QUERY PLAN DELETE FROM articles
             WHERE is_kept = 0 AND is_read = ?1 AND received_at < ?2",
            [0, 0],
            |r| r.get(3),
        )
        .unwrap();
    assert!(plan.contains("idx_articles_purge"), "{plan}");
}

#[test]
fn le_fichier_retrecit_apres_un_nettoyage_meme_pour_une_ancienne_base() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(DB_FILE_NAME);
    {
        // Base d'avant : WAL, sans auto_vacuum, schéma précédent.
        let mut conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "journal_mode", "WAL").unwrap();
        migrations::migrate(&mut conn, &MIGRATIONS[..8]).unwrap();
        let mode: i64 = conn
            .pragma_query_value(None, "auto_vacuum", |r| r.get(0))
            .unwrap();
        assert_eq!(mode, 0);
    }
    let mut db = Database::open(&path).unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let articles: Vec<NewArticle> = (0..500)
        .map(|i| NewArticle {
            content: Some(format!("contenu {i} ").repeat(1000)),
            ..article(Some(&i.to_string()), None, "t")
        })
        .collect();
    db.insert_articles(a, &articles, NOW).unwrap();
    let full = db.size_bytes().unwrap();

    let limits = PurgeLimits {
        unread_before: Some(NOW + 1),
        ..PurgeLimits::default()
    };
    assert_eq!(db.purge_articles(&limits, NOW).unwrap(), 500);
    db.compact().unwrap();
    let after = std::fs::metadata(&path).unwrap().len();
    assert!(after < full / 4, "{full} puis {after} octets");
    assert_eq!(after, db.size_bytes().unwrap());
}

#[test]
fn les_reglages_de_resume_sont_gardes_hors_de_la_sauvegarde() {
    let db = Database::open_in_memory().unwrap();
    let defaults = db.ai_settings().unwrap();
    assert_eq!(defaults, AiSettings::default());
    assert_eq!(defaults.ready(), None);

    db.save_ai_settings(AiProvider::Ollama, "").unwrap();
    assert_eq!(db.ai_settings().unwrap().ready(), None);
    db.save_ai_settings(AiProvider::Ollama, "mistral-secret")
        .unwrap();
    assert_eq!(db.ai_settings().unwrap().ready(), Some(AiProvider::Ollama));

    db.save_ai_settings(AiProvider::Claude, "mistral-secret")
        .unwrap();
    assert_eq!(db.ai_settings().unwrap().ready(), None);
    db.set_has_claude_key(true).unwrap();
    let saved = db.ai_settings().unwrap();
    assert_eq!(saved.ready(), Some(AiProvider::Claude));
    assert_eq!(saved.ollama_model, "mistral-secret");

    let backup = crate::transfer::build_backup(&db, NOW).unwrap();
    let backup = serde_json::to_string(&backup).unwrap();
    for private in ["mistral-secret", "ai_provider", "claude"] {
        assert!(!backup.contains(private), "{private}");
    }

    db.set_has_claude_key(false).unwrap();
    assert_eq!(db.ai_settings().unwrap().ready(), None);

    db.save_ai_settings(AiProvider::Off, "mistral-secret")
        .unwrap();
    assert_eq!(db.ai_settings().unwrap().ready(), None);
}

#[test]
fn les_cve_des_articles_deja_recus_sont_relevees_a_la_mise_a_jour() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tayori.db");
    {
        let mut conn = Connection::open(&path).unwrap();
        migrations::migrate(&mut conn, &MIGRATIONS[..9]).unwrap();
        conn.execute_batch(
            "INSERT INTO sources (id, feed_url, title, created_at) VALUES (1, 'https://a.fr/f', 'A', 0);
             INSERT INTO articles (id, source_id, dedup_key, title, content, received_at, sort_at) VALUES
                (1, 1, 'a', 'Titre', '<p>La faille <b>cve-2021-44228</b></p>', 0, 0),
                (2, 1, 'b', 'Sans faille', NULL, 0, 0);",
        )
        .unwrap();
    }
    let mut db = Database::open(&path).unwrap();
    db.replace_exploited(&["CVE-2021-44228".to_owned()], None, None)
        .unwrap();
    let marked = |db: &Database| -> Vec<i64> {
        let all = db.list_articles(None, 10).unwrap();
        all.iter().filter(|a| a.exploited).map(|a| a.id).collect()
    };
    assert_eq!(marked(&db), [1]);
    drop(db);
    assert_eq!(marked(&Database::open(&path).unwrap()), [1]);
}

#[test]
fn les_non_lus_se_listent_par_date_sans_parcourir_les_lus() {
    let mut db = Database::open_in_memory().unwrap();
    let s = db
        .insert_source(&source("https://exemple.fr/feed"), 0)
        .unwrap();
    remplir(&mut db, s, 2000);
    // Presque tout est lu : parcourir le fil entier serait le plus lent.
    db.conn
        .execute_batch("UPDATE articles SET is_read = (id % 1000 <> 0)")
        .unwrap();
    let query = ArticleQuery {
        unread_only: true,
        limit: 50,
        ..ArticleQuery::default()
    };
    assert_eq!(db.list_articles_page(&query).unwrap().len(), 2);
    let (text, sql) = articles::page_sql(&query).unwrap();
    for analyze in ["", "ANALYZE"] {
        db.conn.execute_batch(analyze).unwrap();
        let plan: Vec<String> = db
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {text}"))
            .unwrap()
            .query_map(sql.params().as_slice(), |row| row.get(3))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let plan = plan.join("\n");
        assert!(plan.contains("idx_articles_unread_sort"), "{plan}");
        assert!(!plan.contains("TEMP B-TREE"), "{plan}");
    }
}

#[test]
fn un_travail_d_un_bloc_est_ecrit_en_entier_ou_pas_du_tout() {
    let mut db = Database::open_in_memory().unwrap();
    let add = |db: &mut Database, n: &str| {
        let id = db.insert_source(&source(&format!("https://exemple.fr/{n}")), 0)?;
        db.insert_articles(id, &[article(Some(n), None, n)], 0)
    };
    let failed: Result<(), String> = db.atomically(|db| {
        add(db, "a")?;
        Err("panne".to_owned())
    });
    assert_eq!(failed.unwrap_err(), "panne");
    assert!(db.list_sources().unwrap().is_empty());
    assert_eq!(db.count_articles(None).unwrap(), 0);
    // La base reste utilisable ensuite.
    db.atomically(|db| add(db, "b")).unwrap();
    assert!(db.conn.is_autocommit());
    assert_eq!(db.count_articles(None).unwrap(), 1);
}

#[test]
fn une_restauration_interrompue_n_ecrit_rien() {
    let mut from = Database::open_in_memory().unwrap();
    let s = from
        .insert_source(&source("https://exemple.fr/feed"), 0)
        .unwrap();
    from.insert_category("IA", None).unwrap();
    let articles = [
        article(Some("a"), None, "Un"),
        article(Some("b"), None, "Panne"),
    ];
    from.insert_articles(s, &articles, 0).unwrap();
    from.mark_all_read(&ArticleFilter::scope(ArticleScope::All), 10)
        .unwrap();
    let backup = crate::transfer::build_backup(&from, 0).unwrap();

    let mut to = Database::open_in_memory().unwrap();
    to.conn
        .execute_batch(
            "CREATE TRIGGER panne BEFORE INSERT ON articles WHEN new.title = 'Panne'
             BEGIN SELECT RAISE(ABORT, 'panne'); END",
        )
        .unwrap();
    assert!(crate::transfer::apply_restore(&mut to, &backup, 0).is_err());
    assert!(to.list_sources().unwrap().is_empty());
    assert!(to.list_categories().unwrap().is_empty());
    assert_eq!(to.count_articles(None).unwrap(), 0);
    to.conn.execute_batch("DROP TRIGGER panne").unwrap();
    let result = crate::transfer::apply_restore(&mut to, &backup, 0).unwrap();
    assert_eq!(result.articles_restored, 2);
}

#[test]
fn la_version_16_reprend_la_derniere_publication_des_sources() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrations::migrate(&mut conn, &MIGRATIONS[..15]).unwrap();
    conn.execute_batch(
        "INSERT INTO sources (id, feed_url, title, created_at)
         VALUES (1, 'https://a.fr/', 'a', 1), (2, 'https://b.fr/', 'b', 1);
         INSERT INTO articles (source_id, dedup_key, title, received_at, sort_at)
         VALUES (1, 'x', 'x', 50, 40), (1, 'y', 'y', 50, 30);",
    )
    .unwrap();
    migrations::migrate(&mut conn, MIGRATIONS).unwrap();
    let last: Vec<Option<i64>> = Database { conn }
        .publications(35)
        .unwrap()
        .iter()
        .map(|p| p.last_article_at)
        .collect();
    assert_eq!(last, [Some(40), None]);
}

// --- Redirections et attentes des flux en HTTP (TAY-47) -------------------------

#[test]
fn la_version_20_oublie_les_redirections_des_flux_en_http() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrations::migrate(&mut conn, &MIGRATIONS[..19]).unwrap();
    conn.execute_batch(
        "INSERT INTO sources (feed_url, title, created_at, moved_to) VALUES
            ('http://a.fr/feed', 'A', 0, 'http://pirate.fr/feed'),
            ('https://b.fr/feed', 'B', 0, 'https://b.fr/rss');",
    )
    .unwrap();
    migrations::migrate(&mut conn, MIGRATIONS).unwrap();
    let db = Database { conn };
    let moved: Vec<_> = db
        .list_sources()
        .unwrap()
        .into_iter()
        .map(|s| s.moved_to)
        .collect();
    assert_eq!(moved, [None, Some("https://b.fr/rss".to_owned())]);
}

#[test]
fn une_redirection_douteuse_attend_d_etre_revue_un_jour_plus_tard() {
    let db = Database::open_in_memory().unwrap();
    let id = db.insert_source(&source("http://a.fr/feed"), NOW).unwrap();
    let to = Some("http://b.fr/feed");
    let proposed = |db: &Database| db.get_source(id).unwrap().unwrap().moved_to;
    db.note_move(id, to, false, NOW).unwrap();
    assert_eq!(proposed(&db), None, "vue une fois");
    db.note_move(id, to, false, NOW + MOVE_CONFIRM_SECS - 1)
        .unwrap();
    assert_eq!(proposed(&db), None, "revue trop tôt");
    db.note_move(id, to, false, NOW + MOVE_CONFIRM_SECS)
        .unwrap();
    assert_eq!(proposed(&db).as_deref(), to, "revue un jour plus tard");
    db.note_move(id, to, false, NOW + 2 * MOVE_CONFIRM_SECS)
        .unwrap();
    assert_eq!(proposed(&db).as_deref(), to, "confirmée, elle le reste");

    // Absente d'un passage, ou vers une autre adresse : elle repart de zéro.
    for gap in [None, Some("http://c.fr/feed")] {
        db.note_move(id, gap, false, NOW).unwrap();
        db.note_move(id, to, false, NOW).unwrap();
        assert_eq!(proposed(&db), None, "{gap:?}");
    }
    // Une redirection sûre est proposée tout de suite.
    db.note_move(id, Some("https://a.fr/feed"), true, NOW)
        .unwrap();
    assert_eq!(proposed(&db).as_deref(), Some("https://a.fr/feed"));
}

#[test]
fn l_attente_des_seuls_flux_en_http_peut_etre_oubliee() {
    let db = Database::open_in_memory().unwrap();
    let ids: Vec<i64> = ["http://a.fr/feed", "https://b.fr/feed", "http://c.fr/feed"]
        .iter()
        .map(|url| db.insert_source(&source(url), NOW).unwrap())
        .collect();
    for &id in &ids {
        db.record_fetch_failure(id, NOW, "attendre", Some(NOW + 3600))
            .unwrap();
    }
    let waiting = |db: &Database| -> Vec<bool> {
        ids.iter()
            .map(|&id| {
                db.fetch_state(id)
                    .unwrap()
                    .unwrap()
                    .retry_after_until
                    .is_some()
            })
            .collect()
    };
    db.forget_insecure_waits(Some(ids[2])).unwrap();
    assert_eq!(waiting(&db), [true, true, false]);
    db.forget_insecure_waits(None).unwrap();
    assert_eq!(waiting(&db), [false, true, false]);
}

// --- Coût d'une page de catégorie (TAY-53) --------------------------------------

/// Instructions exécutées par SQLite pour lire la page `query`.
fn page_steps(db: &Database, query: &ArticleQuery) -> (usize, i32) {
    let (text, sql) = super::articles::page_sql(query).unwrap();
    let mut stmt = db.conn.prepare(&text).unwrap();
    let rows = stmt
        .query_map(sql.params().as_slice(), |_| Ok(()))
        .unwrap()
        .count();
    (rows, stmt.get_status(rusqlite::StatementStatus::VmStep))
}

/// Une page de catégorie coûte de l'ordre de la page fois le nombre de ses
/// sources, pas de la catégorie entière : SQLite lit chaque source dans l'ordre
/// de son index et s'arrête dès que la page ne peut plus changer. Mesuré sur
/// 30 sources : 0,9 ms à 250 articles par source, 1,2 ms à 2 000.
#[test]
fn une_page_de_categorie_ne_lit_pas_toute_la_categorie() {
    let steps = |per_source: usize| {
        let mut db = Database::open_in_memory().unwrap();
        let cat = db.insert_category("C", None).unwrap();
        let other = db.insert_category("D", None).unwrap();
        for s in 0..20 {
            let id = db
                .insert_source(&source(&format!("https://s{s}.fr/feed")), NOW)
                .unwrap();
            db.set_source_category(id, Some(if s % 2 == 0 { cat } else { other }))
                .unwrap();
            remplir(&mut db, id, per_source);
        }
        let first = ArticleQuery {
            scope: ArticleScope::Category(Some(cat)),
            limit: 50,
            ..ArticleQuery::default()
        };
        let next = ArticleQuery {
            before: Some((NOW - 100_000 + 40, 0)),
            unread_only: true,
            ..first.clone()
        };
        [first, next].map(|q| {
            let (rows, steps) = page_steps(&db, &q);
            assert_eq!(rows, 50);
            steps
        })
    };
    let (small, big) = (steps(100), steps(1_000));
    for (small, big) in small.into_iter().zip(big) {
        // Dix fois plus d'articles : presque autant d'instructions.
        assert!(f64::from(big) < f64::from(small) * 1.5, "{small} → {big}");
    }
}

// --- Connexion de lecture (TAY-52) ------------------------------------------------

/// Les listes et les compteurs de la fenêtre passent par une seconde connexion :
/// elle répond pendant qu'une actualisation écrit, et ne peut rien écrire.
#[test]
fn la_connexion_de_lecture_repond_pendant_une_ecriture_et_n_ecrit_jamais() {
    let dir = std::env::temp_dir().join(format!("tayori-lecture-{}", std::process::id()));
    let path = dir.join("tayori.db");
    let mut writer = Database::open(&path).unwrap();
    let cat = writer.insert_category("C", None).unwrap();
    let id = writer
        .insert_source(&source("https://a.fr/feed"), NOW)
        .unwrap();
    writer.set_source_category(id, Some(cat)).unwrap();
    remplir(&mut writer, id, 30);
    writer
        .insert_keyword(
            "article",
            crate::alerts::keywords::KeywordMode::Watch,
            false,
            false,
        )
        .unwrap();
    writer.add_product("OpenSSL").unwrap();

    let reader = Database::open_reader(&path).unwrap();
    // Tout ce que les commandes lisent par elle.
    for query in [
        ArticleQuery {
            limit: 10,
            ..ArticleQuery::default()
        },
        ArticleQuery {
            scope: ArticleScope::Category(Some(cat)),
            products_only: true,
            limit: 10,
            ..ArticleQuery::default()
        },
    ] {
        reader.list_articles_page(&query).unwrap();
    }
    reader.article_twins(1).unwrap();
    reader.list_keywords().unwrap();
    assert_eq!(reader.list_sources().unwrap().len(), 1);
    assert_eq!(reader.list_categories().unwrap().len(), 1);
    assert_eq!(crate::commands::health::all(&reader, NOW).unwrap().len(), 1);

    // Une écriture en cours ne la bloque pas : elle voit l'état d'avant.
    writer
        .conn
        .execute_batch("BEGIN IMMEDIATE; UPDATE articles SET is_read = 1;")
        .unwrap();
    let start = std::time::Instant::now();
    assert_eq!(reader.unread_counts().unwrap().total, 30);
    assert!(start.elapsed() < std::time::Duration::from_secs(1));
    writer.conn.execute_batch("COMMIT").unwrap();
    assert_eq!(reader.unread_counts().unwrap().total, 0);

    // SQLite lui refuse toute écriture.
    assert!(reader.set_read(1, false, NOW).is_err());
    assert!(reader.insert_category("D", None).is_err());
    drop((reader, writer));
    std::fs::remove_dir_all(dir).unwrap();
}

// --- Petites optimisations (TAY-61) ---------------------------------------------

fn plan(db: &Database, sql: &str) -> String {
    db.conn
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .unwrap()
        .query_map([1], |row| row.get::<_, String>(3))
        .unwrap()
        .map(Result::unwrap)
        .collect::<Vec<_>>()
        .join(" | ")
}

#[test]
fn le_nettoyage_lit_les_index_et_la_base_a_un_cache_en_memoire() {
    let db = Database::open_in_memory().unwrap();
    // Une source sous ses plafonds est sautée sur deux comptes d'index.
    for sql in [
        "SELECT count(*) FROM articles WHERE source_id = ?1",
        "SELECT count(*) FROM purged_articles WHERE source_id = ?1",
    ] {
        let plan = plan(&db, sql);
        assert!(
            plan.contains("COVERING INDEX") || plan.contains("PRIMARY KEY"),
            "{plan}"
        );
    }
    let plan = plan(&db, "DELETE FROM purged_articles WHERE purged_at < ?1");
    assert!(plan.contains("idx_purged_articles_at"), "{plan}");

    let pragma = |name| -> i64 {
        db.conn
            .pragma_query_value(None, name, |r| r.get(0))
            .unwrap()
    };
    assert_eq!(pragma("cache_size"), -16_000);
    assert_eq!(pragma("temp_store"), 2, "MEMORY");
}

// --- Filtre « Mes produits » (TAY-60) ---------------------------------------------

/// Le filtre ne refait plus toute la jointure des produits surveillés : sa page
/// coûte autant avec 10 ou 5 000 produits. Mesuré à 200 000 produits et
/// 20 000 articles : 46 ms par page avant, 2 ms après.
#[test]
fn le_filtre_mes_produits_ne_depend_pas_du_nombre_de_produits_surveilles() {
    let steps = |watched: i64| {
        let mut db = Database::open_in_memory().unwrap();
        let id = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
        remplir(&mut db, id, 500);
        db.conn
            .execute(
                "WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < ?1 - 1)
                 INSERT INTO watched_products (project_id, ecosystem, name, version, label)
                 SELECT NULL, 'npm', 'pkg' || i, '1.0.0', 'pkg' || i FROM n",
                [watched],
            )
            .unwrap();
        // Un article sur dix touche `pkg0`, en version 1.0.0 (touchée) ou non.
        db.conn
            .execute_batch(
                "INSERT INTO affected_products (article_id, ecosystem, name, range)
                 SELECT id, 'npm', 'pkg0', CASE WHEN id % 20 = 0 THEN '< 2.0.0' ELSE '< 0.5.0' END
                 FROM articles WHERE id % 10 = 0",
            )
            .unwrap();
        let query = ArticleQuery {
            products_only: true,
            limit: 50,
            ..ArticleQuery::default()
        };
        let (rows, steps) = page_steps(&db, &query);
        assert_eq!(rows, 25, "seuls les articles d'une version touchée");
        steps
    };
    let (few, many) = (steps(10), steps(5_000));
    assert!(f64::from(many) < f64::from(few) * 1.5, "{few} → {many}");
}

// --- Résumés d'articles gardés (TAY-58) -----------------------------------------

#[test]
fn un_resume_garde_ne_ressert_que_pour_la_meme_demande_et_part_avec_l_article() {
    let mut db = Database::open_in_memory().unwrap();
    let id = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    remplir(&mut db, id, 3);
    let ids: Vec<i64> = db
        .list_articles_page(&ArticleQuery {
            limit: 10,
            ..ArticleQuery::default()
        })
        .unwrap()
        .iter()
        .map(|a| a.id)
        .collect();
    db.save_article_summary(ids[0], AiProvider::Claude, "m", "aaa", ("- Un.", true), NOW)
        .unwrap();
    assert_eq!(
        db.article_summary(ids[0], "aaa").unwrap(),
        Some(StoredSummary {
            provider: AiProvider::Claude,
            text: "- Un.".into(),
            truncated: true
        })
    );
    // Autre modèle ou autre texte : autre empreinte, rien ne ressert.
    assert_eq!(db.article_summary(ids[0], "bbb").unwrap(), None);
    assert_eq!(db.article_summary(ids[1], "aaa").unwrap(), None);
    // Le nouveau résumé remplace l'ancien.
    db.save_article_summary(
        ids[0],
        AiProvider::Ollama,
        "n",
        "bbb",
        ("- Deux.", false),
        NOW,
    )
    .unwrap();
    assert_eq!(db.article_summary(ids[0], "aaa").unwrap(), None);
    assert!(db.article_summary(ids[0], "bbb").unwrap().is_some());
    // Un article disparu n'a plus de résumé, et ne peut pas en recevoir.
    db.delete_source(id).unwrap();
    assert_eq!(db.article_summary(ids[0], "bbb").unwrap(), None);
    db.save_article_summary(
        ids[1],
        AiProvider::Claude,
        "m",
        "ccc",
        ("- Trois.", false),
        NOW,
    )
    .unwrap();
    let count: i64 = db
        .conn
        .query_row("SELECT count(*) FROM article_summaries", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn les_resumes_gardes_sont_bornes_et_hors_de_la_sauvegarde() {
    let mut db = Database::open_in_memory().unwrap();
    let id = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let n = MAX_ARTICLE_SUMMARIES as usize + 5;
    remplir(&mut db, id, n);
    let ids: Vec<i64> = db
        .conn
        .prepare("SELECT id FROM articles ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    for (i, &article) in ids.iter().enumerate() {
        let text = format!("- Résumé secret {i}.");
        db.save_article_summary(
            article,
            AiProvider::Claude,
            "m",
            "f",
            (&text, false),
            NOW + i as i64,
        )
        .unwrap();
    }
    let count: u32 = db
        .conn
        .query_row("SELECT count(*) FROM article_summaries", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, MAX_ARTICLE_SUMMARIES);
    // Les plus anciens sont oubliés, les plus récents restent.
    assert_eq!(db.article_summary(ids[0], "f").unwrap(), None);
    assert!(db.article_summary(ids[n - 1], "f").unwrap().is_some());
    let backup = crate::transfer::build_backup(&db, NOW).unwrap();
    let json = serde_json::to_string(&backup).unwrap();
    assert!(!json.contains("Résumé secret"));
}

#[test]
fn seuls_les_articles_a_ecrire_sont_inconnus() {
    let mut db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let b = db.insert_source(&source("https://b.fr/feed"), NOW).unwrap();
    db.insert_articles(a, &[article(Some("connu"), None, "Connu")], NOW)
        .unwrap();
    db.conn
        .execute(
            "INSERT INTO purged_articles VALUES (?1, 'url:https://a.fr/parti', ?2)",
            rusqlite::params![a, NOW],
        )
        .unwrap();
    let recus = [
        article(Some("connu"), None, "Connu"),
        article(Some("neuf"), None, "Neuf"),
        article(None, Some("https://a.fr/parti"), "Supprimé"),
        article(None, None, "Sans identité"),
    ];

    assert_eq!(
        db.known_articles(a, &recus).unwrap(),
        [true, false, true, true]
    );
    // Une autre source ne connaît pas les articles de la première.
    assert_eq!(
        db.known_articles(b, &recus).unwrap(),
        [false, false, false, true]
    );
}

#[test]
fn l_empreinte_du_contenu_recu_est_gardee_puis_effacee() {
    let db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let hash = || db.fetch_state(a).unwrap().unwrap().body_hash;
    assert_eq!(hash(), None);
    db.record_body_hash(a, Some("0123456789abcdef")).unwrap();
    assert_eq!(hash().as_deref(), Some("0123456789abcdef"));
    db.record_body_hash(a, None).unwrap();
    assert_eq!(hash(), None);
}

/// Coût en instructions SQLite des nouveautés après le dernier article.
fn new_items_steps(db: &Database) -> i32 {
    let mut stmt = db.conn.prepare(super::alerts::NEW_ITEMS_SQL).unwrap();
    let last = db.last_article_id().unwrap();
    let rows = stmt
        .query_map(rusqlite::params![last, 50], |_| Ok(()))
        .unwrap()
        .count();
    assert_eq!(rows, 0);
    stmt.get_status(rusqlite::StatementStatus::VmStep)
}

#[test]
fn les_nouveautes_ne_parcourent_pas_tous_les_non_lus() {
    let mut db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let add = |db: &mut Database, from: usize, n: usize| {
        let articles: Vec<_> = (from..from + n)
            .map(|i| article(Some(&format!("g{i}")), None, "Non lu"))
            .collect();
        db.insert_articles(a, &articles, NOW).unwrap();
    };
    add(&mut db, 0, 200);
    let few = new_items_steps(&db);
    add(&mut db, 200, 4000);
    let many = new_items_steps(&db);
    assert!(many < few + 50, "{few} puis {many} instructions");
}

#[test]
fn le_total_seul_des_non_lus_compte_les_doublons_une_fois() {
    let db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let b = db.insert_source(&source("https://b.fr/feed"), NOW).unwrap();
    let mut db = db;
    db.insert_articles(
        a,
        &[
            article(Some("1"), None, "Un"),
            article(Some("2"), None, "Deux"),
        ],
        NOW,
    )
    .unwrap();
    db.insert_articles(b, &[article(Some("1"), None, "Un bis")], NOW)
        .unwrap();
    let first = db.list_articles(None, 10).unwrap();
    let group = first[0].id;
    db.conn
        .execute(
            "UPDATE articles SET group_id = ?1 WHERE title IN ('Un', 'Un bis')",
            [group],
        )
        .unwrap();
    assert_eq!(db.unread_total().unwrap(), 2);
    assert_eq!(db.unread_counts().unwrap().total, 2);
    // Le compte des doublons ne lit que l'index partiel.
    let plan: String = db
        .conn
        .prepare(
            "EXPLAIN QUERY PLAN SELECT COUNT(*) - COUNT(DISTINCT group_id)
             FROM articles INDEXED BY idx_articles_unread_group
             WHERE group_id IS NOT NULL AND is_read = 0",
        )
        .unwrap()
        .query_map([], |row| row.get::<_, String>(3))
        .unwrap()
        .map(Result::unwrap)
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(
        plan.contains("COVERING INDEX idx_articles_unread_group"),
        "{plan}"
    );
}

#[test]
fn le_contenu_vit_dans_sa_table_et_part_avec_l_article() {
    let mut db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let with = NewArticle {
        content: Some("<p>Contenu</p>".to_owned()),
        ..article(Some("1"), Some("https://a.fr/1"), "Avec")
    };
    db.insert_articles(a, &[with, article(Some("2"), None, "Sans")], NOW)
        .unwrap();
    let ids: HashMap<String, i64> = db
        .list_articles(None, 10)
        .unwrap()
        .into_iter()
        .map(|x| (x.title, x.id))
        .collect();
    let content = |db: &Database, id| db.article_content(id).unwrap();
    assert_eq!(
        content(&db, ids["Avec"]),
        Some((Some("<p>Contenu</p>".into()), Some("https://a.fr/1".into())))
    );
    assert_eq!(content(&db, ids["Sans"]), Some((None, None)));

    // L'article entier remplace le contenu, ou le crée.
    for id in [ids["Avec"], ids["Sans"]] {
        assert!(db.save_full_text(id, "<p>Entier</p>", "Entier").unwrap());
        assert_eq!(
            content(&db, id).unwrap().0.as_deref(),
            Some("<p>Entier</p>")
        );
    }
    let count = |db: &Database| -> i64 {
        db.conn
            .query_row("SELECT count(*) FROM article_contents", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(count(&db), 2);
    db.delete_source(a).unwrap();
    assert_eq!(count(&db), 0, "le contenu part avec l'article");
}

#[test]
fn la_migration_deplace_le_contenu_hors_de_la_table_des_articles() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tayori.db");
    {
        let mut conn = Connection::open(&path).unwrap();
        migrations::migrate(&mut conn, &MIGRATIONS[..24]).unwrap();
        conn.execute_batch(
            "INSERT INTO sources (id, feed_url, title, created_at) VALUES (1, 'https://a.fr/f', 'A', 0);
             INSERT INTO articles (id, source_id, dedup_key, title, content, received_at, sort_at) VALUES
                (1, 1, 'a', 'Avec', '<p>gardé</p>', 0, 0),
                (2, 1, 'b', 'Sans', NULL, 0, 0);",
        )
        .unwrap();
    }
    let db = Database::open(&path).unwrap();
    assert_eq!(
        db.article_content(1).unwrap().unwrap().0.as_deref(),
        Some("<p>gardé</p>")
    );
    assert_eq!(db.article_content(2).unwrap().unwrap().0, None);
    let columns: Vec<String> = db
        .conn
        .prepare("SELECT name FROM pragma_table_info('articles')")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(!columns.iter().any(|c| c == "content"), "{columns:?}");
    assert!(columns.iter().any(|c| c == "severity"));
}

#[test]
fn seule_une_lecture_article_par_article_compte_comme_lue() {
    let mut db = Database::open_in_memory().unwrap();
    let a = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let articles: Vec<_> = (0..4)
        .map(|i| article(Some(&format!("g{i}")), None, &format!("A{i}")))
        .collect();
    db.insert_articles(a, &articles, NOW).unwrap();
    let ids: Vec<i64> = db
        .list_articles(None, 10)
        .unwrap()
        .into_iter()
        .map(|x| x.id)
        .collect();
    let opened = |db: &Database| db.publications(0).unwrap()[0].opened;

    db.set_read(ids[0], true, NOW + 10).unwrap();
    db.set_read(ids[1], true, NOW + 20).unwrap();
    // Relire ne change pas la date de la première lecture.
    db.set_read(ids[0], true, NOW + 30).unwrap();
    let read_at: i64 = db
        .conn
        .query_row(
            "SELECT read_at FROM articles WHERE id = ?1",
            [ids[0]],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(read_at, NOW + 10);
    assert_eq!(opened(&db), 2);

    // Remis non lu : il ne compte plus.
    db.set_read(ids[1], false, NOW + 40).unwrap();
    assert_eq!(opened(&db), 1);

    // Tout marquer comme lu ne dit pas que les articles ont été lus.
    db.mark_all_read(&ArticleFilter::scope(ArticleScope::All), NOW + 50)
        .unwrap();
    assert_eq!(db.unread_counts().unwrap().total, 0);
    assert_eq!(opened(&db), 1);
    let p = &db.publications(0).unwrap()[0];
    assert_eq!((p.recent, p.opened), (4, 1));
    assert!(
        db.read_stats_since().unwrap() > 0,
        "notée depuis la création"
    );
}

#[test]
fn les_recherches_enregistrees_sont_bornees() {
    let db = Database::open_in_memory().unwrap();
    let saved = |i: i64| SavedSearch {
        id: 0,
        name: format!("R{i}"),
        search: "rust".into(),
        scope: if i % 2 == 0 {
            ArticleScope::Category(None)
        } else {
            ArticleScope::Kept
        },
        exploited_only: false,
        products_only: i == 3,
    };
    for i in 0..MAX_SAVED_SEARCHES {
        assert!(db.save_search(&saved(i), NOW).unwrap().is_some());
    }
    assert_eq!(db.save_search(&saved(99), NOW).unwrap(), None);
    let all = db.saved_searches().unwrap();
    assert_eq!(all.len() as i64, MAX_SAVED_SEARCHES);
    assert_eq!(all[0].scope, ArticleScope::Category(None));
    assert_eq!(all[3].scope, ArticleScope::Kept);
    assert!(all[3].products_only);
}

// --- Suivi des avis qui touchent mes produits (TAY-68) ---------------------------

#[test]
fn le_filtre_a_traiter_ne_garde_que_les_avis_de_mes_produits_sans_suivi() {
    use super::Triage;
    let mut db = Database::open_in_memory().unwrap();
    let id = db
        .insert_source(&source("https://avis.fr/feed"), NOW)
        .unwrap();
    db.conn
        .execute("UPDATE sources SET is_vuln = 1", [])
        .unwrap();
    let avis = |n: i64, title: &str| NewArticle {
        guid: Some(n.to_string()),
        title: title.into(),
        published_at: Some(NOW - n),
        ..NewArticle::default()
    };
    db.insert_articles(
        id,
        &[
            avis(1, "Faille dans OpenSSL"),
            avis(2, "OpenSSL encore"),
            avis(3, "Faille dans nginx"),
        ],
        NOW,
    )
    .unwrap();
    db.add_product("OpenSSL").unwrap();
    let titles = |db: &Database, pending_only: bool| -> Vec<String> {
        db.list_articles_page(&ArticleQuery {
            products_only: !pending_only,
            pending_only,
            limit: 10,
            ..ArticleQuery::default()
        })
        .unwrap()
        .into_iter()
        .map(|a| a.title)
        .collect()
    };
    assert_eq!(titles(&db, true), ["Faille dans OpenSSL", "OpenSSL encore"]);
    let first = db
        .list_articles_page(&ArticleQuery {
            limit: 10,
            ..ArticleQuery::default()
        })
        .unwrap()
        .into_iter()
        .find(|a| a.title == "Faille dans OpenSSL")
        .unwrap();
    assert_eq!(first.triage, None);

    assert!(db.set_triage(first.id, Some(Triage::Fixed)).unwrap());
    assert_eq!(titles(&db, true), ["OpenSSL encore"]);
    // Le suivi ne retire rien de « mes produits ».
    assert_eq!(titles(&db, false).len(), 2);
    let article = db.get_article(first.id).unwrap().unwrap();
    assert_eq!(article.triage, Some(Triage::Fixed));

    // « Tout marquer comme lu » suit le même filtre.
    let filter = ArticleFilter {
        pending_only: true,
        ..ArticleFilter::scope(ArticleScope::All)
    };
    assert_eq!(db.mark_all_read(&filter, NOW).unwrap(), 1);

    assert!(db.set_triage(first.id, Some(Triage::NotAffected)).unwrap());
    assert_eq!(
        db.get_article(first.id).unwrap().unwrap().triage,
        Some(Triage::NotAffected)
    );
    assert!(db.set_triage(first.id, None).unwrap());
    assert_eq!(titles(&db, true).len(), 2, "de nouveau à traiter");
    assert!(!db.set_triage(9999, Some(Triage::Fixed)).unwrap());
    // La base refuse toute autre valeur.
    assert!(
        db.conn
            .execute("UPDATE articles SET triage = 'x'", [])
            .is_err()
    );
}

// --- Surlignages (TAY-69) ----------------------------------------------------------

#[test]
fn les_surlignages_sont_bornes_et_protegent_leur_article_du_nettoyage() {
    let mut db = Database::open_in_memory().unwrap();
    let id = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let post = |n: i64| NewArticle {
        guid: Some(n.to_string()),
        title: format!("Billet {n}"),
        published_at: Some(NOW - n),
        ..NewArticle::default()
    };
    db.insert_articles(id, &[post(1), post(2)], NOW).unwrap();
    let ids: Vec<i64> = db
        .list_articles_page(&ArticleQuery {
            limit: 10,
            ..ArticleQuery::default()
        })
        .unwrap()
        .iter()
        .map(|a| a.id)
        .collect();
    let (kept, other) = (ids[0], ids[1]);

    let h = db
        .add_highlight(kept, "un passage", "ma note", NOW)
        .unwrap()
        .unwrap();
    assert_eq!(
        (h.article_id, h.quote.as_str(), h.note.as_str()),
        (kept, "un passage", "ma note")
    );
    assert_eq!(
        db.add_highlight(9999, "x", "", NOW).unwrap(),
        None,
        "article inconnu"
    );
    assert!(db.set_highlight_note(h.id, "autre note").unwrap());
    assert_eq!(db.article_highlights(kept).unwrap()[0].note, "autre note");
    let all = db.all_highlights().unwrap();
    assert_eq!((all.len(), all[0].article_title.as_str()), (1, "Billet 1"));

    // La base refuse un passage vide ou trop long.
    assert!(db.add_highlight(kept, "", "", NOW).is_err());
    assert!(db.add_highlight(kept, &"a".repeat(2001), "", NOW).is_err());

    // Le nettoyage garde l'article surligné, et lui seul.
    let limits = PurgeLimits {
        unread_before: Some(NOW + 1),
        ..PurgeLimits::default()
    };
    assert_eq!(db.purge_articles(&limits, NOW).unwrap(), 1);
    assert!(db.get_article(kept).unwrap().is_some());
    assert!(db.get_article(other).unwrap().is_none());

    // Au plus MAX_HIGHLIGHTS_PER_ARTICLE par article.
    for i in 1..MAX_HIGHLIGHTS_PER_ARTICLE {
        db.add_highlight(kept, &format!("p{i}"), "", NOW)
            .unwrap()
            .unwrap();
    }
    assert_eq!(db.add_highlight(kept, "de trop", "", NOW).unwrap(), None);

    assert!(db.delete_highlight(h.id).unwrap());
    assert!(!db.delete_highlight(h.id).unwrap());
    // Supprimé, l'article emporte ses surlignages.
    db.delete_source(id).unwrap();
    assert!(db.all_highlights().unwrap().is_empty());
}

// --- Cartes du fil (TAY-73) --------------------------------------------------------

#[test]
fn l_image_d_un_article_est_gardee_en_https_seulement() {
    let mut db = Database::open_in_memory().unwrap();
    let id = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let post = |n: i64, image: Option<&str>| NewArticle {
        guid: Some(n.to_string()),
        title: format!("Billet {n}"),
        published_at: Some(NOW - n),
        image: image.map(str::to_owned),
        ..NewArticle::default()
    };
    db.insert_articles(
        id,
        &[
            post(1, Some("https://cdn.a.fr/1.jpg")),
            post(2, Some("http://cdn.a.fr/2.jpg")),
            post(3, None),
        ],
        NOW,
    )
    .unwrap();
    let list = db
        .list_articles_page(&ArticleQuery {
            limit: 10,
            ..ArticleQuery::default()
        })
        .unwrap();
    let with_image: Vec<(&str, bool)> = list
        .iter()
        .map(|a| (a.title.as_str(), a.has_image))
        .collect();
    assert_eq!(
        with_image,
        [("Billet 1", true), ("Billet 2", false), ("Billet 3", false)]
    );
    assert_eq!(
        db.article_image_url(list[0].id).unwrap().as_deref(),
        Some("https://cdn.a.fr/1.jpg")
    );
    assert_eq!(db.article_image_url(list[1].id).unwrap(), None);
    assert_eq!(db.article_image_url(9999).unwrap(), None);
    // La base refuse toute autre adresse.
    assert!(
        db.conn
            .execute("UPDATE articles SET image_url = 'javascript:x'", [])
            .is_err()
    );

    assert!(!db.feed_cards().unwrap(), "la liste par défaut");
    db.set_feed_cards(true).unwrap();
    assert!(db.feed_cards().unwrap());
}

// --- Vidéos YouTube (TAY-77) -------------------------------------------------------

#[test]
fn un_article_connu_sans_contenu_recoit_celui_du_flux_une_seule_fois() {
    let mut db = Database::open_in_memory().unwrap();
    let id = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let mut entry = article(Some("1"), Some("https://a.fr/1"), "Titre");
    db.insert_articles(id, std::slice::from_ref(&entry), NOW)
        .unwrap();
    let read = |db: &Database| {
        let a = db.list_articles(None, 10).unwrap().remove(0);
        (db.article_content(a.id).unwrap().unwrap().0, a.summary)
    };
    assert_eq!(read(&db), (None, None));

    entry.content = Some("<p>Description zébrée</p>".into());
    entry.summary = Some("Description".into());
    let report = db
        .insert_articles(id, std::slice::from_ref(&entry), NOW)
        .unwrap();
    assert_eq!((report.inserted, report.already_known), (0, 1));
    let filled = (
        Some("<p>Description zébrée</p>".to_owned()),
        Some("Description".to_owned()),
    );
    assert_eq!(read(&db), filled);
    let search = ArticleQuery {
        search: Some("zébrée".into()),
        limit: 10,
        ..ArticleQuery::default()
    };
    assert_eq!(db.list_articles_page(&search).unwrap().len(), 1);

    // Un contenu déjà là n'est pas réécrit.
    entry.content = Some("<p>Autre</p>".into());
    entry.summary = Some("Autre".into());
    db.insert_articles(id, &[entry], NOW).unwrap();
    assert_eq!(read(&db), filled);
}

#[test]
fn une_video_ne_se_charge_jamais_en_entier() {
    let mut db = Database::open_in_memory().unwrap();
    let id = db.insert_source(&source("https://a.fr/feed"), NOW).unwrap();
    let video = article(
        Some("1"),
        Some("https://www.youtube.com/watch?v=a"),
        "Vidéo",
    );
    let text = article(Some("2"), Some("https://a.fr/2"), "Texte");
    db.insert_articles(id, &[video, text], NOW).unwrap();
    db.set_source_load_full(id, true).unwrap();
    for a in db.list_articles(None, 10).unwrap() {
        let expected = if a.title == "Texte" {
            FullText::Automatic
        } else {
            FullText::Unavailable
        };
        assert_eq!(db.full_text(a.id).unwrap(), expected, "{}", a.title);
    }
}

#[test]
fn la_version_31_retire_les_menus_de_youtube_et_fait_relire_ses_flux() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrations::migrate(&mut conn, &MIGRATIONS[..30]).unwrap();
    conn.execute_batch(
        "INSERT INTO sources (id, feed_url, title, created_at, etag, body_hash) VALUES
            (1, 'https://www.youtube.com/feeds/videos.xml?channel_id=x', 'Y', 1, 'e', 'h'),
            (2, 'https://a.fr/', 'a', 1, 'e', 'h');
         INSERT INTO articles (id, source_id, dedup_key, title, url, received_at, sort_at, is_full)
         VALUES (1, 1, 'v', 'Vidéo', 'https://www.youtube.com/watch?v=v', 50, 40, 1),
                (2, 2, 'a', 'Texte', 'https://a.fr/1', 50, 30, 1);
         INSERT INTO article_contents VALUES (1, 'menus'), (2, 'texte');
         INSERT INTO articles_fts (rowid, title, summary, body)
         VALUES (1, 'Vidéo', '', 'menus'), (2, 'Texte', '', 'texte');",
    )
    .unwrap();
    migrations::migrate(&mut conn, MIGRATIONS).unwrap();
    let list = |sql: &str| -> Vec<i64> {
        conn.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(list("SELECT article_id FROM article_contents"), [2]);
    assert_eq!(list("SELECT id FROM articles WHERE is_full = 1"), [2]);
    assert_eq!(
        list("SELECT id FROM sources WHERE etag IS NOT NULL AND body_hash IS NOT NULL"),
        [2]
    );
    let found = "SELECT rowid FROM articles_fts WHERE articles_fts MATCH ";
    assert!(list(&format!("{found}'menus'")).is_empty());
    assert_eq!(list(&format!("{found}'vidéo'")), [1]);
}
