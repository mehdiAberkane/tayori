use super::health::{adopt, all};
use crate::db::{Database, NewArticle, NewSource, PurgeLimits};

const NOW: i64 = 1_797_508_800;
const DAY: i64 = 86_400;

fn source(db: &Database, url: &str, created_at: i64) -> i64 {
    let source = NewSource {
        feed_url: url.to_owned(),
        site_url: None,
        title: url.to_owned(),
        category_id: None,
        link_selector: None,
    };
    db.insert_source(&source, created_at).unwrap()
}

fn article(days_ago: i64) -> NewArticle {
    NewArticle {
        guid: Some(format!("g{days_ago}")),
        title: format!("Article {days_ago}"),
        published_at: Some(NOW - days_ago * DAY),
        ..NewArticle::default()
    }
}

#[test]
fn la_derniere_publication_survit_au_nettoyage() {
    let mut db = Database::open_in_memory().unwrap();
    let id = source(&db, "https://a.fr/feed", NOW - 200 * DAY);
    let silent = source(&db, "https://b.fr/feed", NOW - 200 * DAY);
    // Le plus récent n'arrive pas en dernier.
    db.insert_articles(id, &[article(100), article(120)], NOW - 100 * DAY)
        .unwrap();
    db.record_fetch_success(id, NOW, None).unwrap();
    let limits = PurgeLimits {
        read_before: Some(NOW),
        unread_before: Some(NOW),
        forget_before: 0,
    };
    db.purge_articles(&limits, NOW).unwrap();
    assert_eq!(db.count_articles(None).unwrap(), 0);
    let health = all(&db, NOW).unwrap();
    assert_eq!(health[0].source_id, id);
    assert_eq!(health[0].last_article_at, Some(NOW - 100 * DAY));
    assert_eq!(health[0].per_week, Some(0.0));
    assert_eq!(health[0].suggested_minutes, Some(1440));
    assert_eq!(health[1].source_id, silent);
    assert_eq!(health[1].last_article_at, None);
}

#[test]
fn adopter_une_adresse_garde_les_articles() {
    let mut db = Database::open_in_memory().unwrap();
    let id = source(&db, "http://a.fr/feed", NOW);
    db.insert_articles(id, &[article(1)], NOW).unwrap();
    db.record_fetch_success(id, NOW, Some((Some("\"v1\""), None)))
        .unwrap();
    db.record_fetch_failure(id, NOW, "panne", Some(NOW + 60))
        .unwrap();
    assert!(
        adopt(&db, id)
            .unwrap_err()
            .contains("pas de nouvelle adresse")
    );

    db.note_move(id, Some("https://a.fr/rss"), true, 0).unwrap();
    let adopted = adopt(&db, id).unwrap();
    assert_eq!(adopted.feed_url, "https://a.fr/rss");
    assert_eq!(
        (
            adopted.moved_to,
            adopted.last_error,
            adopted.consecutive_failures
        ),
        (None, None, 0)
    );
    let state = db.fetch_state(id).unwrap().unwrap();
    assert_eq!((state.etag, state.retry_after_until), (None, None));
    assert_eq!(db.count_articles(Some(id)).unwrap(), 1);
}

#[test]
fn une_adresse_interne_ou_deja_suivie_n_est_pas_adoptee() {
    let db = Database::open_in_memory().unwrap();
    let id = source(&db, "https://a.fr/feed", NOW);
    source(&db, "https://b.fr/feed", NOW);
    for (to, reason) in [
        ("http://192.168.1.1/feed", "interne"),
        ("https://b.fr/feed", "une autre source"),
    ] {
        db.note_move(id, Some(to), true, 0).unwrap();
        let error = adopt(&db, id).unwrap_err();
        assert!(error.contains(reason), "{error}");
        let kept = db.get_source(id).unwrap().unwrap();
        assert_eq!(kept.feed_url, "https://a.fr/feed");
    }
    assert!(adopt(&db, 999).is_err());
}
