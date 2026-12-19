use super::*;
use crate::db::{ArticleQuery, ArticleScope, NewArticle, NewSource};

const NOW: i64 = 1_765_000_000;

#[test]
fn les_adresses_qui_menent_a_la_meme_page_ont_la_meme_cle() {
    let key = url_key("https://exemple.fr/a/b?id=3&x=1").unwrap();
    for same in [
        "http://www.exemple.fr/a/b/?x=1&id=3",
        "https://EXEMPLE.fr/a/b?utm_source=rss&id=3&x=1&fbclid=z#suite",
        " https://exemple.fr/a/b?id=3&at_medium=RSS&x=1&UTM_Campaign=c ",
    ] {
        assert_eq!(url_key(same).as_deref(), Some(key.as_str()), "{same}");
    }
    for other in [
        "https://exemple.fr/a/b?id=4&x=1",
        "https://exemple.fr/A/b?id=3&x=1",
        "https://blog.exemple.fr/a/b?id=3&x=1",
        "https://exemple.fr:8443/a/b?id=3&x=1",
        "https://exemple.fr/a/b?id=3&x=1#!/c",
    ] {
        assert_ne!(url_key(other).unwrap(), key, "{other}");
    }
    let long = format!("https://exemple.fr/{}", "a".repeat(MAX_KEY_BYTES));
    for none in [
        "https://exemple.fr/",
        "https://exemple.fr/?utm_source=rss#haut",
        "ftp://exemple.fr/a",
        "pas une adresse",
        &long,
    ] {
        assert_eq!(url_key(none), None, "{none}");
    }
}

#[test]
fn les_titres_proches_ont_la_meme_cle_et_les_vagues_n_en_ont_pas() {
    let key = title_key("Rust 1.92 est sorti : les nouveautés", "Blog").unwrap();
    assert_eq!(key, "rust 1 92 est sorti les nouveautes");
    for same in [
        "RUST 1.92 est sorti, les nouveautes !",
        "Rust 1.92 est sorti : les nouveautés - Le Journal",
    ] {
        assert_eq!(title_key(same, "Le Journal").as_ref(), Some(&key), "{same}");
    }
    assert_ne!(
        title_key("Rust 1.93 est sorti : les nouveautés", ""),
        Some(key)
    );
    for vague in ["", "Édito", "Revue de presse", "a b c d e", "Le Journal"] {
        assert_eq!(title_key(vague, "Le Journal"), None, "{vague}");
    }
}

struct Feeds {
    db: Database,
    ids: Vec<i64>,
}

impl Feeds {
    fn new(n: usize) -> Self {
        let db = Database::open_in_memory().unwrap();
        let ids = (0..n)
            .map(|i| {
                let source = NewSource {
                    feed_url: format!("https://s{i}.fr/feed"),
                    title: format!("Source {i}"),
                    site_url: None,
                    category_id: None,
                    link_selector: None,
                };
                db.insert_source(&source, NOW).unwrap()
            })
            .collect();
        Self { db, ids }
    }

    /// Reçoit un article et rend son identifiant.
    fn receive(&mut self, source: usize, title: &str, url: &str, at: i64) -> i64 {
        let article = NewArticle {
            guid: Some(format!("{title} {url} {at}")),
            url: Some(url.to_owned()),
            title: title.to_owned(),
            published_at: Some(at),
            ..NewArticle::default()
        };
        let report = self
            .db
            .insert_articles(self.ids[source], &[article], NOW.max(at))
            .unwrap();
        assert_eq!(report.inserted, 1);
        self.db.conn.last_insert_rowid_of_articles()
    }

    fn rows(&self, query: &ArticleQuery) -> Vec<(i64, u32)> {
        let limit = if query.limit == 0 { 50 } else { query.limit };
        let query = ArticleQuery {
            limit,
            ..query.clone()
        };
        let page = self.db.list_articles_page(&query).unwrap();
        page.iter().map(|a| (a.id, a.sources)).collect()
    }

    fn all(&self) -> Vec<(i64, u32)> {
        self.rows(&ArticleQuery::default())
    }
}

trait LastArticle {
    fn last_insert_rowid_of_articles(&self) -> i64;
}

impl LastArticle for Connection {
    fn last_insert_rowid_of_articles(&self) -> i64 {
        self.query_row("SELECT max(id) FROM articles", [], |r| r.get(0))
            .unwrap()
    }
}

#[test]
fn une_adresse_commune_fait_un_seul_groupe_depliable() {
    let mut f = Feeds::new(3);
    let a = f.receive(0, "Annonce", "https://exemple.fr/annonce", NOW - 50);
    let b = f.receive(
        1,
        "Une annonce",
        "https://www.exemple.fr/annonce/?utm_source=x",
        NOW - 40,
    );
    let alone = f.receive(1, "Autre chose", "https://exemple.fr/autre", NOW - 30);
    assert_eq!(f.all(), [(alone, 1), (a, 2)]);
    let c = f.receive(2, "Annonce !", "http://exemple.fr/annonce#suite", NOW - 60);
    assert_eq!(
        f.all(),
        [(alone, 1), (a, 3)],
        "le premier reçu représente le groupe"
    );

    let twins = |id| -> Vec<i64> {
        let twins = f.db.article_twins(id).unwrap();
        twins.iter().map(|a| a.id).collect()
    };
    assert_eq!(twins(b), [a, c]);
    assert_eq!(twins(a), [b, c]);
    assert!(twins(alone).is_empty());
}

#[test]
fn un_titre_commun_ne_reunit_que_des_sources_differentes_et_proches() {
    let mut f = Feeds::new(3);
    let title = "Mises à jour de sécurité de Windows";
    let a = f.receive(0, title, "https://a.fr/1", NOW - 10 * DAY);
    let b = f.receive(1, &title.to_uppercase(), "https://b.fr/1", NOW - 9 * DAY);
    let later = f.receive(2, title, "https://c.fr/1", NOW);
    let again = f.receive(0, title, "https://a.fr/2", NOW - 9 * DAY);
    let mut rows = f.all();
    rows.sort_unstable();
    assert_eq!(rows, [(a, 2), (later, 1), (again, 1)]);
    assert_eq!(f.db.article_twins(a).unwrap()[0].id, b);
}

#[test]
fn un_flux_qui_repete_son_adresse_ne_se_regroupe_pas_avec_lui_meme() {
    let mut f = Feeds::new(2);
    for n in 0..60 {
        f.receive(
            0,
            &format!("Version {n}"),
            "https://exemple.fr/versions",
            NOW - n,
        );
    }
    assert_eq!(f.all().len(), 50);
    f.receive(1, "Versions", "https://exemple.fr/versions", NOW);
    f.receive(1, "Versions bis", "https://exemple.fr/versions", NOW);
    let sizes = f.rows(&ArticleQuery {
        limit: 100,
        ..ArticleQuery::default()
    });
    assert_eq!(sizes.len(), 60);
    assert!(sizes.iter().all(|(_, sources)| *sources <= 2));
}

#[test]
fn le_groupe_suit_les_filtres_et_la_pagination() {
    let mut f = Feeds::new(2);
    let a = f.receive(
        0,
        "Annonce ancienne",
        "https://exemple.fr/annonce",
        NOW - 50,
    );
    let mid = f.receive(0, "Entre les deux", "https://exemple.fr/milieu", NOW - 45);
    let b = f.receive(1, "Annonce", "https://exemple.fr/annonce", NOW - 40);
    let scope = |id| ArticleQuery {
        scope: ArticleScope::Source(id),
        ..ArticleQuery::default()
    };
    assert_eq!(f.rows(&scope(f.ids[0])), [(mid, 1), (a, 2)]);
    assert_eq!(f.rows(&scope(f.ids[1])), [(b, 2)]);
    let search = ArticleQuery {
        search: Some("ancienne".into()),
        ..ArticleQuery::default()
    };
    assert_eq!(f.rows(&search), [(a, 2)], "le premier reçu correspond");
    assert_eq!(f.all(), [(mid, 1), (a, 2)]);
    let next = ArticleQuery {
        before: Some((NOW - 45, mid)),
        ..ArticleQuery::default()
    };
    assert_eq!(f.rows(&next), [(a, 2)], "pas de doublon page suivante");
    let last = ArticleQuery {
        before: Some((NOW - 50, a)),
        ..ArticleQuery::default()
    };
    assert!(f.rows(&last).is_empty());
}

#[test]
fn lire_un_article_lit_ses_doublons_de_meme_adresse_et_le_total_le_compte_une_fois() {
    let mut f = Feeds::new(2);
    let a = f.receive(0, "Annonce", "https://exemple.fr/annonce", NOW - 50);
    let b = f.receive(1, "Annonce", "https://exemple.fr/annonce", NOW - 40);
    let alone = f.receive(0, "Autre", "https://exemple.fr/autre", NOW - 30);
    let counts = f.db.unread_counts().unwrap();
    assert_eq!(counts.total, 2);
    assert_eq!(counts.by_source.iter().map(|c| c.count).sum::<u64>(), 3);

    assert!(f.db.set_read(b, true, NOW).unwrap());
    let read = |id| f.db.get_article(id).unwrap().unwrap().is_read;
    assert!(read(a) && read(b) && !read(alone));
    assert!(f.db.set_read(a, false, NOW).unwrap());
    assert!(!read(a) && read(b), "non lu ne touche que lui");
    assert!(f.db.set_read(alone, true, NOW).unwrap());
    assert_eq!(f.db.unread_counts().unwrap().total, 1);
    assert!(!f.db.set_read(9999, true, NOW).unwrap());
}

#[test]
fn supprimer_une_source_defait_le_groupe() {
    let mut f = Feeds::new(2);
    let a = f.receive(0, "Annonce", "https://exemple.fr/annonce", NOW - 50);
    f.receive(1, "Annonce", "https://exemple.fr/annonce", NOW - 40);
    f.db.delete_source(f.ids[1]).unwrap();
    assert_eq!(f.all(), [(a, 1)]);
}

#[test]
fn les_articles_deja_recus_sont_regroupes_une_seule_fois() {
    let mut f = Feeds::new(2);
    let a = f.receive(0, "Annonce", "https://exemple.fr/annonce", NOW - 50);
    let b = f.receive(1, "Annonce", "https://exemple.fr/annonce", NOW - 40);
    let reset = "UPDATE articles SET group_id = NULL, url_key = NULL, title_key = NULL";
    f.db.conn.execute_batch(reset).unwrap();
    f.db.group_old_articles().unwrap();
    assert_eq!(f.all(), [(b, 1), (a, 1)], "déjà fait à l'ouverture");
    f.db.conn
        .execute("DELETE FROM settings WHERE key = ?1", [KEY_GROUPED])
        .unwrap();
    f.db.group_old_articles().unwrap();
    assert_eq!(f.all(), [(a, 2)]);
}

// TAY-45 : un flux suivi mais hostile recopie le titre d'un article d'une
// source de confiance, avec son propre lien et son propre contenu.
#[test]
fn recopier_un_titre_ne_prend_pas_la_place_de_l_article_ni_ne_le_fait_lire() {
    let mut f = Feeds::new(2);
    let title = "Faille critique dans le serveur de messagerie";
    let original = f.receive(0, title, "https://confiance.fr/faille", NOW - 50);
    let copy = f.receive(1, title, "https://hostile.fr/faille", NOW - 40);
    assert_eq!(f.all(), [(original, 2)], "l'original représente le groupe");

    let read = |id| f.db.get_article(id).unwrap().unwrap().is_read;
    assert!(f.db.set_read(copy, true, NOW).unwrap());
    assert!(
        read(copy) && !read(original),
        "lire la copie ne lit pas l'original"
    );
    let unread = ArticleQuery {
        unread_only: true,
        ..ArticleQuery::default()
    };
    assert_eq!(f.rows(&unread), [(original, 2)]);

    f.db.set_read(copy, false, NOW).unwrap();
    assert!(f.db.set_read(original, true, NOW).unwrap());
    assert!(read(original) && !read(copy), "ni l'inverse");
    assert_eq!(
        f.rows(&unread),
        [(copy, 2)],
        "la copie reste à lire, signalée"
    );
    assert_eq!(f.db.unread_counts().unwrap().total, 1);
}

#[test]
fn le_resume_du_jour_part_du_premier_article_recu() {
    let mut f = Feeds::new(2);
    let title = "Faille critique dans le serveur de messagerie";
    f.receive(0, title, "https://confiance.fr/faille", NOW - 50);
    let copy = f.receive(1, title, "https://hostile.fr/faille", NOW - 40);
    let sources = |f: &Feeds| -> Vec<String> {
        let found = f.db.digest_articles(None, 0, 10, |_, _| true).unwrap();
        found.into_iter().map(|a| a.source).collect()
    };
    assert_eq!(sources(&f), ["Source 0"]);
    f.db.set_read(f.db.article_twins(copy).unwrap()[0].id, true, NOW)
        .unwrap();
    assert_eq!(sources(&f), ["Source 1"], "l'original lu, la copie reste");
}

#[test]
fn un_avis_de_securite_n_est_jamais_cache_par_un_article() {
    let mut f = Feeds::new(2);
    let vuln = "UPDATE sources SET is_vuln = 1 WHERE id = ?1";
    f.db.conn.execute(vuln, [f.ids[0]]).unwrap();
    let title = "Multiples vulnérabilités dans MariaDB";
    let advisory = f.receive(0, title, "https://exemple.fr/avis", NOW - 50);
    let news = f.receive(1, title, "https://exemple.fr/avis", NOW - 40);
    assert_eq!(f.all(), [(news, 1), (advisory, 1)]);
}

#[test]
fn la_liste_et_le_regroupement_se_servent_de_leurs_index() {
    let f = Feeds::new(1);
    let plan = |sql: &str| -> String {
        let mut stmt =
            f.db.conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap();
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>();
        rows.unwrap().join(" | ")
    };
    let (text, _) = crate::db::articles::page_sql(&ArticleQuery::default()).unwrap();
    let list = text.replace(":before_sort", "5").replace(":before_id", "5");
    let list = plan(&list.replace(":limit", "5"));
    assert!(
        list.contains("SEARCH older USING INDEX idx_articles_group")
            || list.contains("SEARCH older USING COVERING INDEX idx_articles_group"),
        "{list}"
    );
    let find = |key| {
        let mut sql = find_sql(key);
        for n in 1..=6 {
            sql = sql.replace(&format!("?{n}"), "5");
        }
        plan(&sql)
    };
    assert!(find("url_key").contains("idx_articles_url_key"));
    assert!(find("title_key").contains("idx_articles_title_key"));
}
