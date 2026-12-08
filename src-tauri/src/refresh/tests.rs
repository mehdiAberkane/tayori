use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use url::Url;

use super::*;
use crate::db::NewSource;
use crate::feeds::parse_articles;
use crate::net::Fetched;

const NOW: i64 = 1_765_000_000;

const RSS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0"><channel><title>Blog</title><link>https://exemple.fr/</link>
  <item>
    <title>Premier &amp; <![CDATA[<b>gras</b>]]></title>
    <link>https://exemple.fr/1</link>
    <guid isPermaLink="false">id-1</guid>
    <description><![CDATA[<p>Résumé <script>alert(1)</script>avec <a href="https://x.fr">lien</a></p>]]></description>
    <author>moi@exemple.fr (Moi)</author>
    <pubDate>Mon, 1 Dec 2026 8:00:00 +0100</pubDate>
  </item>
  <item>
    <title>Second</title>
    <guid>https://exemple.fr/2</guid>
    <pubDate>pas une date</pubDate>
  </item>
</channel></rss>"#;

const ATOM: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom"><title>Atom</title><id>urn:a</id>
  <updated>2026-12-05T08:00:00Z</updated>
  <entry>
    <title type="html">Entrée &lt;em&gt;Atom&lt;/em&gt;</title>
    <id>urn:a:1</id>
    <link rel="alternate" href="/billet-1"/>
    <updated>2026-12-05T08:00:00Z</updated>
    <author><name>Auteur Atom</name></author>
    <content type="html">&lt;p&gt;Contenu &lt;img src="https://exemple.fr/i.png"&gt;&lt;/p&gt;</content>
  </entry>
</feed>"#;

const JSON_FEED: &str = r#"{"version":"https://jsonfeed.org/version/1.1","title":"J",
  "items":[
    {"id":"j1","url":"https://json.fr/1","title":"Un","content_text":"Texte un","date_published":"2026-12-04T10:00:00Z"},
    {"id":"j2","url":"https://json.fr/2","title":"Deux","content_html":"<p>Deux</p>"}
  ]}"#;

fn url(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn modified(body: &str, etag: Option<&str>) -> Result<Conditional, NetError> {
    Ok(Conditional::Modified(Fetched {
        url: url("https://exemple.fr/feed"),
        content_type: None,
        body: body.as_bytes().to_vec(),
        validators: Validators {
            etag: etag.map(str::to_owned),
            last_modified: None,
        },
    }))
}

/// Faux réseau : chaque adresse rejoue ses réponses dans l'ordre (la dernière
/// est répétée). Garde les validateurs reçus et mesure le parallélisme.
#[derive(Default)]
struct FakeFeeds {
    responses: HashMap<String, Mutex<VecDeque<Result<Conditional, NetError>>>>,
    calls: Mutex<Vec<(String, Validators)>>,
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
    delay: Option<Duration>,
}

impl FakeFeeds {
    fn on(mut self, feed: &str, replies: Vec<Result<Conditional, NetError>>) -> Self {
        self.responses
            .insert(feed.to_owned(), Mutex::new(replies.into()));
        self
    }

    fn calls(&self) -> Vec<(String, Validators)> {
        self.calls.lock().unwrap().clone()
    }
}

impl FeedFetch for FakeFeeds {
    async fn fetch_conditional(
        &self,
        u: &Url,
        _max: usize,
        validators: &Validators,
    ) -> Result<Conditional, NetError> {
        self.calls
            .lock()
            .unwrap()
            .push((u.to_string(), validators.clone()));
        let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_in_flight.fetch_max(now, Ordering::SeqCst);
        if let Some(delay) = self.delay {
            tokio::time::sleep(delay).await;
        }
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        let Some(queue) = self.responses.get(u.as_str()) else {
            return Err(NetError::HttpStatus(404));
        };
        let mut queue = queue.lock().unwrap();
        if queue.len() > 1 {
            queue.pop_front().unwrap()
        } else {
            queue.front().cloned().unwrap()
        }
    }
}

fn db_with(feeds: &[&str]) -> (Mutex<Database>, Vec<i64>) {
    let db = Database::open_in_memory().unwrap();
    let ids = feeds
        .iter()
        .map(|f| {
            db.insert_source(
                &NewSource {
                    feed_url: (*f).to_owned(),
                    site_url: None,
                    title: (*f).to_owned(),
                    category_id: None,
                },
                NOW - 1000,
            )
            .unwrap()
        })
        .collect();
    (Mutex::new(db), ids)
}

// --- Analyse des articles -----------------------------------------------------

#[test]
fn les_articles_rss_sont_lus_en_texte_brut() {
    let a = parse_articles(RSS.as_bytes(), &url("https://exemple.fr/feed")).unwrap();

    assert_eq!(a.len(), 2);
    assert_eq!(a[0].guid.as_deref(), Some("id-1"));
    assert_eq!(a[0].url.as_deref(), Some("https://exemple.fr/1"));
    assert_eq!(a[0].title, "Premier & gras");
    let resume = a[0].summary.as_deref().unwrap();
    assert_eq!(resume, "Résumé avec lien");
    assert!(a[0].published_at.is_some(), "date approximative tolérée");
    assert!(
        a[0].content.as_deref().unwrap().contains("<script>"),
        "le contenu reste brut, nettoyé seulement à l'affichage"
    );
    // guid qui est une adresse : il sert de lien ; date illisible : absente.
    assert_eq!(a[1].url.as_deref(), Some("https://exemple.fr/2"));
    assert_eq!(a[1].published_at, None);
}

#[test]
fn les_articles_atom_et_json_feed_sont_lus() {
    let atom = parse_articles(ATOM.as_bytes(), &url("https://exemple.fr/atom.xml")).unwrap();
    assert_eq!(atom[0].title, "Entrée Atom");
    assert_eq!(atom[0].url.as_deref(), Some("https://exemple.fr/billet-1"));
    assert_eq!(atom[0].author.as_deref(), Some("Auteur Atom"));
    assert_eq!(atom[0].summary.as_deref(), Some("Contenu"));

    let json = parse_articles(JSON_FEED.as_bytes(), &url("https://json.fr/feed.json")).unwrap();
    assert_eq!(json.len(), 2);
    assert_eq!(json[0].url.as_deref(), Some("https://json.fr/1"));
    assert_eq!(json[1].summary.as_deref(), Some("Deux"));
}

#[test]
fn un_flux_en_iso_8859_1_est_decode() {
    let mut body = b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><rss version=\"2.0\"><channel><title>T</title><item><title>Caf".to_vec();
    body.push(0xE9); // « é » en ISO-8859-1
    body.extend_from_slice(b"</title><guid>1</guid></item></channel></rss>");

    let a = parse_articles(&body, &url("https://exemple.fr/feed")).unwrap();

    assert_eq!(a[0].title, "Café");
}

#[test]
fn un_lien_d_article_dangereux_est_ignore() {
    let rss = r#"<rss version="2.0"><channel><title>T</title>
      <item><title>a</title><guid isPermaLink="false">1</guid><link>javascript:alert(1)</link></item>
    </channel></rss>"#;
    let a = parse_articles(rss.as_bytes(), &url("https://exemple.fr/feed")).unwrap();
    assert_eq!(a[0].url, None);
}

#[test]
fn un_flux_mal_forme_est_une_erreur() {
    assert!(parse_articles(b"<rss><channel><item>", &url("https://exemple.fr/feed")).is_err());
    assert!(
        parse_articles(
            b"<html><body>page</body></html>",
            &url("https://exemple.fr/")
        )
        .is_err()
    );
}

#[test]
fn le_nombre_d_articles_gardes_par_flux_est_borne() {
    let mut rss = String::from(r#"<rss version="2.0"><channel><title>T</title>"#);
    for i in 0..(feeds::MAX_ENTRIES_PER_FEED + 50) {
        rss.push_str(&format!("<item><title>{i}</title><guid>{i}</guid></item>"));
    }
    rss.push_str("</channel></rss>");
    let a = parse_articles(rss.as_bytes(), &url("https://exemple.fr/feed")).unwrap();
    assert_eq!(a.len(), feeds::MAX_ENTRIES_PER_FEED);
}

// --- Actualisation -------------------------------------------------------------

#[tokio::test]
async fn les_trois_formats_de_flux_sont_enregistres() {
    let (db, ids) = db_with(&["https://a.fr/rss", "https://b.fr/atom", "https://c.fr/json"]);
    let net = FakeFeeds::default()
        .on("https://a.fr/rss", vec![modified(RSS, None)])
        .on("https://b.fr/atom", vec![modified(ATOM, None)])
        .on("https://c.fr/json", vec![modified(JSON_FEED, None)]);

    let report = refresh_all(&net, &db, NOW).await.unwrap();

    assert_eq!(report.new_articles, 5);
    assert_eq!(report.failed, 0);
    let db = db.lock().unwrap();
    assert_eq!(db.count_articles(Some(ids[0])).unwrap(), 2);
    assert_eq!(db.count_articles(Some(ids[1])).unwrap(), 1);
    assert_eq!(db.count_articles(Some(ids[2])).unwrap(), 2);
    let s = db.get_source(ids[0]).unwrap().unwrap();
    assert_eq!(s.last_fetched_at, Some(NOW));
    assert_eq!(s.last_error, None);
}

#[tokio::test]
async fn deux_actualisations_de_suite_ne_creent_aucun_doublon() {
    let (db, ids) = db_with(&["https://a.fr/rss"]);
    let net = FakeFeeds::default().on("https://a.fr/rss", vec![modified(RSS, None)]);

    let premier = refresh_all(&net, &db, NOW).await.unwrap();
    let second = refresh_all(&net, &db, NOW + 60).await.unwrap();

    assert_eq!(premier.new_articles, 2);
    assert_eq!(second.new_articles, 0);
    assert_eq!(db.lock().unwrap().count_articles(Some(ids[0])).unwrap(), 2);
}

#[tokio::test]
async fn un_flux_inchange_n_ecrit_aucun_article_et_garde_ses_validateurs() {
    let (db, ids) = db_with(&["https://a.fr/rss"]);
    let net = FakeFeeds::default().on(
        "https://a.fr/rss",
        vec![modified(RSS, Some("\"v1\"")), Ok(Conditional::NotModified)],
    );
    refresh_all(&net, &db, NOW).await.unwrap();
    let avant = db.lock().unwrap().list_articles(None, 100).unwrap();

    let report = refresh_all(&net, &db, NOW + 60).await.unwrap();

    assert_eq!(report.sources[0].outcome, SourceOutcome::NotModified);
    let calls = net.calls();
    assert_eq!(
        calls[0].1,
        Validators::default(),
        "première fois : rien à envoyer"
    );
    assert_eq!(calls[1].1.etag.as_deref(), Some("\"v1\""), "ETag renvoyé");
    let db = db.lock().unwrap();
    assert_eq!(
        db.list_articles(None, 100).unwrap(),
        avant,
        "aucun article écrit"
    );
    let state = db.fetch_state(ids[0]).unwrap().unwrap();
    assert_eq!(
        state.etag.as_deref(),
        Some("\"v1\""),
        "le 304 ne l'efface pas"
    );
    assert_eq!(
        db.get_source(ids[0]).unwrap().unwrap().last_fetched_at,
        Some(NOW + 60)
    );
}

#[tokio::test]
async fn une_source_en_erreur_ne_bloque_pas_les_autres_et_garde_son_erreur() {
    let (db, ids) = db_with(&[
        "https://ok.fr/rss",
        "https://casse.fr/rss",
        "https://gros.fr/rss",
    ]);
    let net = FakeFeeds::default()
        .on("https://ok.fr/rss", vec![modified(RSS, None)])
        .on(
            "https://casse.fr/rss",
            vec![modified("<rss><channel>", None)],
        )
        .on(
            "https://gros.fr/rss",
            vec![Err(NetError::TooLarge {
                max_bytes: MAX_FEED_BYTES,
            })],
        );

    let report = refresh_all(&net, &db, NOW).await.unwrap();

    assert_eq!(report.new_articles, 2);
    assert_eq!(report.failed, 2);
    let db = db.lock().unwrap();
    let casse = db.get_source(ids[1]).unwrap().unwrap();
    assert!(casse.last_error.unwrap().contains("illisible"));
    let gros = db.get_source(ids[2]).unwrap().unwrap();
    assert!(gros.last_error.unwrap().contains("trop volumineuse"));
    assert_eq!(db.count_articles(Some(ids[2])).unwrap(), 0);
}

#[tokio::test]
async fn une_erreur_est_effacee_au_passage_reussi_suivant() {
    let (db, ids) = db_with(&["https://a.fr/rss"]);
    let net = FakeFeeds::default().on(
        "https://a.fr/rss",
        vec![Err(NetError::HttpStatus(500)), modified(RSS, None)],
    );

    refresh_all(&net, &db, NOW).await.unwrap();
    assert!(
        db.lock()
            .unwrap()
            .get_source(ids[0])
            .unwrap()
            .unwrap()
            .last_error
            .is_some()
    );

    refresh_all(&net, &db, NOW + 60).await.unwrap();
    assert_eq!(
        db.lock()
            .unwrap()
            .get_source(ids[0])
            .unwrap()
            .unwrap()
            .last_error,
        None
    );
}

#[tokio::test]
async fn retry_after_est_respecte() {
    let (db, ids) = db_with(&["https://a.fr/rss"]);
    let net = FakeFeeds::default().on(
        "https://a.fr/rss",
        vec![
            Err(NetError::RetryLater { after_secs: 600 }),
            modified(RSS, None),
        ],
    );

    refresh_all(&net, &db, NOW).await.unwrap();
    let plus_tot = refresh_all(&net, &db, NOW + 300).await.unwrap();
    let apres = refresh_all(&net, &db, NOW + 601).await.unwrap();

    assert_eq!(
        plus_tot.sources[0].outcome,
        SourceOutcome::Postponed { until: NOW + 600 }
    );
    assert_eq!(net.calls().len(), 2, "aucune requête pendant l'attente");
    assert_eq!(apres.new_articles, 2);
    let db = db.lock().unwrap();
    assert_eq!(
        db.fetch_state(ids[0]).unwrap().unwrap().retry_after_until,
        None
    );
}

#[tokio::test]
async fn une_seule_source_peut_etre_actualisee() {
    let (db, ids) = db_with(&["https://a.fr/rss", "https://b.fr/atom"]);
    let net = FakeFeeds::default()
        .on("https://a.fr/rss", vec![modified(RSS, None)])
        .on("https://b.fr/atom", vec![modified(ATOM, None)]);

    let report = refresh_sources(&net, &db, vec![ids[1]], NOW).await;

    assert_eq!(report.new_articles, 1);
    assert_eq!(net.calls().len(), 1);
    assert_eq!(net.calls()[0].0, "https://b.fr/atom");
}

#[tokio::test]
async fn une_source_supprimee_est_signalee_sans_requete() {
    let (db, _) = db_with(&[]);
    let net = FakeFeeds::default();

    let report = refresh_sources(&net, &db, vec![99], NOW).await;

    assert_eq!(report.sources[0].outcome, SourceOutcome::Missing);
    assert!(net.calls().is_empty());
}

#[tokio::test]
async fn les_sources_sont_actualisees_en_parallele_avec_une_limite() {
    let feeds: Vec<String> = (0..12).map(|i| format!("https://s{i}.fr/rss")).collect();
    let refs: Vec<&str> = feeds.iter().map(String::as_str).collect();
    let (db, _) = db_with(&refs);
    let mut net = FakeFeeds {
        delay: Some(Duration::from_millis(30)),
        ..FakeFeeds::default()
    };
    for f in &feeds {
        net = net.on(f, vec![modified(RSS, None)]);
    }

    let report = refresh_all(&net, &db, NOW).await.unwrap();

    assert_eq!(report.sources.len(), 12);
    let max = net.max_in_flight.load(Ordering::SeqCst);
    assert!(max > 1, "en parallèle (max = {max})");
    assert!(
        max <= MAX_PARALLEL_SOURCES,
        "limite respectée (max = {max})"
    );
}
