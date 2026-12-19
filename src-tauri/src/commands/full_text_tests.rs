use std::sync::atomic::{AtomicUsize, Ordering};

use url::Url;

use super::*;
use crate::commands::reader::view_of;
use crate::db::{ArticleQuery, NewArticle, NewSource};
use crate::net::{Fetched, NetError};

struct Page {
    content_type: &'static str,
    calls: AtomicUsize,
}

impl Page {
    fn new(content_type: &'static str) -> Self {
        Self {
            content_type,
            calls: AtomicUsize::new(0),
        }
    }
}

impl Fetch for Page {
    async fn fetch(&self, url: &Url, _max: usize) -> Result<Fetched, NetError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let text = "<p>Un long paragraphe de la page, avec le mot ornithorynque dedans.</p>";
        Ok(Fetched {
            url: url.clone(),
            content_type: Some(self.content_type.to_owned()),
            body: format!("<article>{}</article>", text.repeat(6)).into_bytes(),
            validators: Default::default(),
            moved_to: None,
        })
    }
}

/// Une source et un article à l'adresse donnée ; rend leurs identifiants.
fn with(url: Option<&str>) -> (Mutex<Database>, i64, i64) {
    let mut db = Database::open_in_memory().unwrap();
    let source = NewSource {
        feed_url: "https://exemple.fr/feed".to_owned(),
        site_url: None,
        title: "Exemple".to_owned(),
        category_id: None,
        link_selector: None,
    };
    let source = db.insert_source(&source, 0).unwrap();
    db.insert_articles(source, &[article(url)], 10).unwrap();
    let id = db.list_articles(None, 1).unwrap()[0].id;
    (Mutex::new(db), source, id)
}

fn article(url: Option<&str>) -> NewArticle {
    NewArticle {
        guid: Some("1".to_owned()),
        url: url.map(str::to_owned),
        title: "Billet".to_owned(),
        content: Some("<p>Extrait mammifère</p>".to_owned()),
        ..NewArticle::default()
    }
}

fn found(db: &Database, search: &str) -> usize {
    let query = ArticleQuery {
        search: Some(search.to_owned()),
        limit: 10,
        ..ArticleQuery::default()
    };
    db.list_articles_page(&query).unwrap().len()
}

#[tokio::test]
async fn un_article_tronque_est_charge_en_entier_une_seule_fois() {
    let (db, source, id) = with(Some("https://exemple.fr/1"));
    let net = Page::new("text/html; charset=utf-8");
    assert_eq!(
        db.lock().unwrap().full_text(id).unwrap(),
        FullText::Available
    );
    load(&db, &net, id).await.unwrap();
    load(&db, &net, id).await.unwrap();
    assert_eq!(net.calls.load(Ordering::Relaxed), 1);

    let mut db = db.into_inner().unwrap();
    let (view, _) = view_of(&db, id).unwrap();
    assert_eq!((view.content.len(), view.full_text), (6, FullText::Loaded));
    assert_eq!(found(&db, "ornithorynque"), 1, "la recherche suit");
    assert_eq!(found(&db, "mammifère"), 0);
    assert_eq!(found(&db, "Billet"), 1);

    // Une actualisation ne ramène pas l'extrait.
    db.insert_articles(source, &[article(Some("https://exemple.fr/1"))], 20)
        .unwrap();
    assert_eq!(view_of(&db, id).unwrap().0.content.len(), 6);
    assert!(!db.save_full_text(99, "x", "x").unwrap());
}

#[tokio::test]
async fn une_adresse_interne_ou_absente_et_un_pdf_sont_refuses() {
    let net = Page::new("text/html");
    for url in [
        None,
        Some("http://127.0.0.1/admin"),
        Some("http://192.168.1.1/"),
        Some("file:///etc/passwd"),
        Some("https://moi:secret@exemple.fr/"),
    ] {
        let (db, _, id) = with(url);
        load(&db, &net, id).await.unwrap_err();
    }
    assert_eq!(net.calls.load(Ordering::Relaxed), 0);

    let (db, _, id) = with(Some("https://exemple.fr/1.pdf"));
    let error = load(&db, &Page::new("application/pdf"), id).await;
    assert!(error.unwrap_err().contains("page web"));
    assert_eq!(
        db.lock().unwrap().full_text(id).unwrap(),
        FullText::Available
    );
}

#[test]
fn une_source_peut_demander_l_article_entier_des_l_ouverture() {
    let (db, source, id) = with(Some("https://exemple.fr/1"));
    let db = db.into_inner().unwrap();
    assert!(db.set_source_load_full(source, true).unwrap());
    assert_eq!(db.full_text(id).unwrap(), FullText::Automatic);
    assert!(db.get_source(source).unwrap().unwrap().load_full);
    assert!(!db.set_source_load_full(99, true).unwrap());
    assert_eq!(db.full_text(99).unwrap(), FullText::Unavailable);
}
