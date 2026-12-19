use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use url::Url;

use super::schedule::{PURGE_EVERY_SECS, purge_limits};
use super::*;
use crate::db::{MAX_ARTICLES_PER_SOURCE, NewArticle, NewSource};
use crate::feeds::{self, MAX_FEED_BYTES, parse_articles};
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
        moved_to: None,
    }))
}

/// La même réponse, arrivée par une redirection définitive.
fn moved(reply: Result<Conditional, NetError>, to: Option<&str>) -> Result<Conditional, NetError> {
    let moved_to = to.map(url);
    reply.map(|r| match r {
        Conditional::Modified(fetched) => Conditional::Modified(Fetched {
            moved_to,
            ..fetched
        }),
        Conditional::NotModified { .. } => Conditional::NotModified { moved_to },
    })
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
                    link_selector: None,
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
        vec![
            modified(RSS, Some("\"v1\"")),
            Ok(Conditional::NotModified { moved_to: None }),
        ],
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
async fn un_contenu_identique_n_est_ni_relu_ni_reecrit() {
    let (db, ids) = db_with(&["https://a.fr/rss"]);
    // Un serveur sans validateurs : il renvoie tout, mais l'ETag peut changer.
    let net = FakeFeeds::default().on(
        "https://a.fr/rss",
        vec![modified(RSS, None), modified(RSS, Some("\"v2\""))],
    );
    refresh_all(&net, &db, NOW).await.unwrap();
    db.lock()
        .unwrap()
        .mark_all_read(
            &crate::db::ArticleFilter::scope(crate::db::ArticleScope::All),
            NOW,
        )
        .unwrap();
    let avant = db.lock().unwrap().list_articles(None, 100).unwrap();

    let report = refresh_all(&net, &db, NOW + 60).await.unwrap();

    assert_eq!(report.sources[0].outcome, SourceOutcome::NotModified);
    let db = db.lock().unwrap();
    assert_eq!(db.list_articles(None, 100).unwrap(), avant);
    let state = db.fetch_state(ids[0]).unwrap().unwrap();
    assert_eq!(
        state.etag.as_deref(),
        Some("\"v2\""),
        "nouveaux validateurs gardés"
    );
    assert_eq!(
        db.get_source(ids[0]).unwrap().unwrap().last_fetched_at,
        Some(NOW + 60)
    );
}

#[tokio::test]
async fn seul_le_nouvel_article_d_un_flux_change_est_indexe() {
    let (db, ids) = db_with(&["https://a.fr/rss"]);
    let plus = RSS.replace(
        "<item>",
        "<item><title>Tout neuf</title><guid>neuf</guid>\
         <description>contenu introuvable ailleurs</description></item><item>",
    );
    let net = FakeFeeds::default().on(
        "https://a.fr/rss",
        vec![modified(RSS, None), modified(&plus, None)],
    );
    refresh_all(&net, &db, NOW).await.unwrap();

    let report = refresh_source(&net, &db, ids[0], NOW + 60).await;

    assert_eq!(report.outcome, SourceOutcome::Updated { new_articles: 1 });
    let db = db.lock().unwrap();
    let found = db
        .list_articles_page(&crate::db::ArticleQuery {
            search: Some("introuvable".into()),
            limit: 10,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].title, "Tout neuf");
    assert!(db.fetch_state(ids[0]).unwrap().unwrap().body_hash.is_some());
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

// --- Page web suivie -------------------------------------------------------------

const PAGE_LISTE: &str = r#"<html><body>
  <article><h2><a href="https://exemple.fr/billets/1">Billet un</a></h2></article>
  <article><h2><a href="https://exemple.fr/billets/2">Billet deux</a></h2></article>
</body></html>"#;

const PAGE_PLUS: &str = r#"<html><body>
  <article><h2><a href="https://exemple.fr/billets/3">Billet trois</a></h2></article>
  <article><h2><a href="https://exemple.fr/billets/1">Billet un</a></h2></article>
  <article><h2><a href="https://exemple.fr/billets/2">Billet deux</a></h2></article>
</body></html>"#;

const PAGE_REFAITE: &str =
    r#"<html><body><div class="carte"><a href="/x">X</a></div></body></html>"#;

#[tokio::test]
async fn une_page_suivie_cree_un_article_par_nouveau_lien_et_signale_un_changement_de_structure() {
    let db = Database::open_in_memory().unwrap();
    let id = db
        .insert_source(
            &NewSource {
                feed_url: "https://exemple.fr/feed".to_owned(),
                site_url: None,
                title: "Page".to_owned(),
                category_id: None,
                link_selector: Some("article h2 a".to_owned()),
            },
            NOW - 1000,
        )
        .unwrap();
    let db = Mutex::new(db);
    let net = FakeFeeds::default().on(
        "https://exemple.fr/feed",
        vec![
            modified(PAGE_LISTE, None),
            modified(PAGE_PLUS, None),
            modified(PAGE_REFAITE, None),
        ],
    );

    let premier = refresh_source(&net, &db, id, NOW).await;
    assert_eq!(premier.outcome, SourceOutcome::Updated { new_articles: 2 });
    // Seul le nouveau lien devient un article.
    let second = refresh_source(&net, &db, id, NOW + 60).await;
    assert_eq!(second.outcome, SourceOutcome::Updated { new_articles: 1 });

    // La page a changé de structure : erreur lisible, gardée sur la source ;
    // les articles déjà là restent.
    let troisieme = refresh_source(&net, &db, id, NOW + 120).await;
    let SourceOutcome::Failed { error } = troisieme.outcome else {
        panic!("attendu un échec : {troisieme:?}");
    };
    assert!(error.contains("article h2 a"), "{error}");
    assert!(error.contains("structure de la page"), "{error}");
    let db = db.lock().unwrap();
    let source = db.get_source(id).unwrap().unwrap();
    assert_eq!(source.last_error.as_deref(), Some(error.as_str()));
    assert_eq!(source.kind, "page");
    assert_eq!(db.count_articles(Some(id)).unwrap(), 3);
}

// --- Planification (sans réseau ni horloge) ----------------------------------
mod planification {
    use super::super::schedule::*;
    use crate::db::ScheduleState;

    const NOW: i64 = 1_765_000_000;
    const MIN: i64 = 60;

    fn state(last: Option<i64>, failures: u32) -> ScheduleState {
        ScheduleState {
            source_id: 1,
            last_fetched_at: last,
            interval_minutes: None,
            consecutive_failures: failures,
            retry_after_until: None,
            min_interval_minutes: 5,
        }
    }

    #[test]
    fn une_page_suivie_est_actualisee_moins_souvent() {
        let page = ScheduleState {
            min_interval_minutes: crate::kinds::PAGE_MIN_INTERVAL_MINUTES,
            ..state(Some(NOW), 0)
        };
        let min = i64::from(crate::kinds::PAGE_MIN_INTERVAL_MINUTES);
        // L'intervalle par défaut (30 min) est relevé pour une page.
        assert_eq!(next_due(&page, 30), NOW + min * MIN);
        let propre = ScheduleState {
            interval_minutes: Some(5),
            ..page
        };
        assert_eq!(next_due(&propre, 30), NOW + min * MIN);
        // Un intervalle plus long que le minimum est gardé.
        let longue = ScheduleState {
            interval_minutes: Some(600),
            ..page
        };
        assert_eq!(next_due(&longue, 30), NOW + 600 * MIN);
    }

    #[test]
    fn une_source_jamais_lue_est_due_tout_de_suite() {
        assert_eq!(due_sources(&[state(None, 0)], NOW, 30, false), [1]);
    }

    #[test]
    fn la_prochaine_echeance_suit_l_intervalle_par_defaut_ou_celui_de_la_source() {
        let s = state(Some(NOW), 0);
        assert_eq!(next_due(&s, 30), NOW + 30 * MIN);
        let propre = ScheduleState {
            interval_minutes: Some(120),
            ..s
        };
        assert_eq!(next_due(&propre, 30), NOW + 120 * MIN);
        // Avant l'échéance : rien ; à l'échéance : due.
        assert!(due_sources(&[s], NOW + 29 * MIN, 30, false).is_empty());
        assert_eq!(due_sources(&[s], NOW + 30 * MIN, 30, false), [1]);
    }

    #[test]
    fn l_intervalle_est_borne() {
        let s = ScheduleState {
            interval_minutes: Some(1),
            ..state(Some(NOW), 0)
        };
        assert_eq!(
            next_due(&s, 30),
            NOW + i64::from(MIN_INTERVAL_MINUTES) * MIN
        );
        let s = ScheduleState {
            interval_minutes: Some(u32::MAX),
            ..s
        };
        assert_eq!(
            next_due(&s, 30),
            NOW + i64::from(MAX_INTERVAL_MINUTES) * MIN
        );
    }

    #[test]
    fn une_source_en_erreur_est_reessayee_de_moins_en_moins_souvent() {
        let delais: Vec<i64> = (0..8)
            .map(|f| next_due(&state(Some(NOW), f), 30) - NOW)
            .collect();
        assert_eq!(
            delais,
            [
                30 * MIN,
                60 * MIN,
                120 * MIN,
                240 * MIN,
                480 * MIN,
                960 * MIN,
                MAX_BACKOFF_SECS,
                MAX_BACKOFF_SECS
            ]
        );
        assert!(delais.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn le_recul_ne_raccourcit_jamais_un_long_intervalle() {
        let s = ScheduleState {
            interval_minutes: Some(3 * 24 * 60),
            ..state(Some(NOW), 5)
        };
        assert_eq!(next_due(&s, 30) - NOW, 3 * 86_400);
        assert_eq!(delay_secs(10, 200), MAX_BACKOFF_SECS, "pas de débordement");
    }

    #[test]
    fn retry_after_est_toujours_respecte() {
        let s = ScheduleState {
            retry_after_until: Some(NOW + 5 * 3600),
            ..state(Some(NOW - 3600), 0)
        };
        assert_eq!(next_due(&s, 30), NOW + 5 * 3600);
        assert!(due_sources(&[s], NOW, 30, true).is_empty(), "même forcé");
        assert_eq!(due_sources(&[s], NOW + 5 * 3600, 30, false), [1]);
    }

    #[test]
    fn forcer_actualise_les_sources_saines_et_les_autres_gardent_leur_recul() {
        let saine = state(Some(NOW - MIN), 0);
        let en_echec = ScheduleState {
            source_id: 2,
            ..state(Some(NOW - MIN), 3)
        };
        assert_eq!(due_sources(&[saine, en_echec], NOW, 30, true), [1]);
        assert!(due_sources(&[saine, en_echec], NOW, 30, false).is_empty());
    }

    #[test]
    fn une_source_est_signalee_apres_plusieurs_echecs() {
        assert!(!is_flagged(FLAG_AFTER_FAILURES - 1));
        assert!(is_flagged(FLAG_AFTER_FAILURES));
    }

    #[test]
    fn la_date_de_nettoyage_suit_la_duree_de_conservation() {
        assert_eq!(purge_before(NOW, 30), Some(NOW - 30 * 86_400));
        assert_eq!(purge_before(NOW, 0), None, "0 : garder pour toujours");
    }
}

// --- Passages automatiques ---------------------------------------------------

use super::scheduler::{RefreshEvent, Scheduler, run_pass};

fn no_event(_: RefreshEvent) {}

#[tokio::test]
async fn hors_ligne_aucune_requete_ne_part() {
    let feeds = FakeFeeds::default().on("https://a.fr/feed", vec![modified(RSS, None)]);
    let (db, _) = db_with(&["https://a.fr/feed"]);
    let scheduler = Scheduler::default();
    scheduler.set_online(false);

    assert!(
        run_pass(&scheduler, &feeds, &db, NOW, true, &no_event)
            .await
            .is_none()
    );
    assert!(feeds.calls().is_empty());

    scheduler.set_online(true);
    let report = run_pass(&scheduler, &feeds, &db, NOW, true, &no_event)
        .await
        .unwrap();
    assert_eq!(report.new_articles, 2, "reprise au retour du réseau");
}

#[tokio::test]
async fn un_passage_n_actualise_que_les_sources_dues_et_previent_la_fenetre() {
    let feeds = FakeFeeds::default()
        .on("https://a.fr/feed", vec![modified(RSS, None)])
        .on("https://b.fr/feed", vec![modified(ATOM, None)]);
    let (db, ids) = db_with(&["https://a.fr/feed", "https://b.fr/feed"]);
    let scheduler = Scheduler::default();
    // b vient d'être lue : pas encore due (intervalle de 30 minutes).
    db.lock()
        .unwrap()
        .record_fetch_success(ids[1], NOW - 60, None)
        .unwrap();

    let events = Mutex::new(Vec::new());
    let emit = |e: RefreshEvent| events.lock().unwrap().push(e);
    let report = run_pass(&scheduler, &feeds, &db, NOW, false, &emit)
        .await
        .unwrap();

    assert_eq!(report.sources.len(), 1);
    assert_eq!(report.sources[0].source_id, ids[0]);
    assert_eq!(feeds.calls().len(), 1);
    let events = events.into_inner().unwrap();
    assert_eq!(events[0], RefreshEvent::Started { sources: 1 });
    assert!(matches!(&events[1], RefreshEvent::Finished { at, .. } if *at == NOW));

    // Rien de dû : aucun passage, aucun événement.
    assert!(
        run_pass(&scheduler, &feeds, &db, NOW + 60, false, &no_event)
            .await
            .is_none()
    );
    assert_eq!(feeds.calls().len(), 1);
}

#[tokio::test]
async fn les_echecs_d_affilee_sont_comptes_puis_remis_a_zero() {
    let feeds = FakeFeeds::default().on(
        "https://a.fr/feed",
        vec![
            Err(NetError::Timeout),
            Err(NetError::HttpStatus(500)),
            Err(NetError::Timeout),
            modified(RSS, None),
        ],
    );
    let (db, ids) = db_with(&["https://a.fr/feed"]);
    let failures = |db: &Mutex<Database>| {
        db.lock()
            .unwrap()
            .get_source(ids[0])
            .unwrap()
            .unwrap()
            .consecutive_failures
    };
    for n in 1..=3 {
        refresh_source(&feeds, &db, ids[0], NOW).await;
        assert_eq!(failures(&db), n);
    }
    refresh_source(&feeds, &db, ids[0], NOW).await;
    assert_eq!(failures(&db), 0);
}

#[tokio::test]
async fn un_passage_nettoie_les_vieux_articles_lus_mais_jamais_les_gardes() {
    let feeds = FakeFeeds::default();
    let (db, ids) = db_with(&["https://a.fr/feed"]);
    {
        let mut db = db.lock().unwrap();
        let articles: Vec<_> = ["vieux-lu", "vieux-garde", "vieux-non-lu", "recent-lu"]
            .iter()
            .map(|g| NewArticle {
                guid: Some((*g).to_owned()),
                title: (*g).to_owned(),
                ..NewArticle::default()
            })
            .collect();
        db.insert_articles(ids[0], &articles[..3], NOW - 40 * 86_400)
            .unwrap();
        db.insert_articles(ids[0], &articles[3..], NOW - 86_400)
            .unwrap();
        for a in db.list_articles(None, 10).unwrap() {
            if a.title != "vieux-non-lu" {
                db.set_read(a.id, true, NOW).unwrap();
            }
            if a.title == "vieux-garde" {
                db.set_kept(a.id, true).unwrap();
            }
        }
        // La source vient d'être lue : le passage ne fait que nettoyer.
        db.record_fetch_success(ids[0], NOW, None).unwrap();
    }

    run_pass(&Scheduler::default(), &feeds, &db, NOW, false, &no_event).await;

    let mut titres: Vec<_> = db
        .lock()
        .unwrap()
        .list_articles(None, 10)
        .unwrap()
        .into_iter()
        .map(|a| a.title)
        .collect();
    titres.sort();
    assert_eq!(titres, ["recent-lu", "vieux-garde", "vieux-non-lu"]);
}

#[tokio::test]
async fn un_article_nettoye_ne_revient_pas_s_il_est_encore_dans_le_flux() {
    // Le flux change un peu : un contenu identique ne serait même pas relu.
    let changed = RSS.replace("<title>Blog</title>", "<title>Blog !</title>");
    let feeds = FakeFeeds::default().on(
        "https://a.fr/feed",
        vec![modified(RSS, None), modified(&changed, None)],
    );
    let (db, ids) = db_with(&["https://a.fr/feed"]);
    refresh_source(&feeds, &db, ids[0], NOW - 40 * 86_400).await;
    {
        let mut db = db.lock().unwrap();
        db.mark_all_read(
            &crate::db::ArticleFilter::scope(crate::db::ArticleScope::All),
            NOW,
        )
        .unwrap();
        assert_eq!(db.purge_articles(&purge_limits(NOW, 30), NOW).unwrap(), 2);
    }
    let report = refresh_source(&feeds, &db, ids[0], NOW).await;
    assert_eq!(report.outcome, SourceOutcome::Updated { new_articles: 0 });
    assert_eq!(db.lock().unwrap().count_articles(None).unwrap(), 0);
}

#[tokio::test]
async fn les_reglages_par_defaut_puis_enregistres_sont_relus() {
    let (db, ids) = db_with(&["https://a.fr/feed"]);
    let db = db.into_inner().unwrap();
    assert_eq!(db.settings().unwrap(), crate::db::Settings::default());
    let s = crate::db::Settings {
        refresh_interval_minutes: 60,
        keep_read_days: 0,
        load_images: true,
        generic_user_agent: true,
    };
    db.save_settings(&s).unwrap();
    assert_eq!(db.settings().unwrap(), s);
    assert!(db.set_source_interval(ids[0], Some(15)).unwrap());
    assert_eq!(db.schedule_states().unwrap()[0].interval_minutes, Some(15));
}

#[test]
fn actualiser_depuis_la_zone_de_notification_force_un_passage_complet_une_fois() {
    let scheduler = Scheduler::default();
    assert!(!scheduler.take_force());
    scheduler.refresh_now();
    assert!(scheduler.take_force());
    assert!(!scheduler.take_force());
}

// --- Flux hostile -------------------------------------------------------------------

/// Un flux de 10 Mo fait de balises imbriquées est lu vite (en secondes même
/// sans optimisation ; l'ancienne lecture aurait pris des heures), et les autres
/// sources n'attendent pas la fin de son analyse.
#[tokio::test]
async fn un_flux_hostile_est_lu_vite_et_ne_retarde_pas_les_autres() {
    let nested = "<div>".repeat(MAX_FEED_BYTES / 10 - 200);
    let item = |guid: u8| {
        format!(
            "<item><guid>{guid}</guid><title>Piège</title>\
             <description><![CDATA[début {nested}]]></description></item>"
        )
    };
    let hostile = format!(
        r#"<?xml version="1.0"?><rss version="2.0"><channel><title>H</title>{}{}</channel></rss>"#,
        item(1),
        item(2)
    );
    assert!(hostile.len() > MAX_FEED_BYTES * 9 / 10 && hostile.len() <= MAX_FEED_BYTES);
    let (db, ids) = db_with(&["https://hostile.fr/rss", "https://ok.fr/rss"]);
    let net = FakeFeeds::default()
        .on("https://hostile.fr/rss", vec![modified(&hostile, None)])
        .on("https://ok.fr/rss", vec![modified(RSS, None)]);

    let start = std::time::Instant::now();
    let finished = Mutex::new(Vec::new());
    let run = async |id: i64| {
        let report = refresh_source(&net, &db, id, NOW).await;
        finished.lock().unwrap().push(id);
        report.outcome
    };
    let (slow, quick) = tokio::join!(run(ids[0]), run(ids[1]));

    assert_eq!(slow, SourceOutcome::Updated { new_articles: 2 });
    assert_eq!(quick, SourceOutcome::Updated { new_articles: 2 });
    assert_eq!(*finished.lock().unwrap(), [ids[1], ids[0]]);
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "{:?}",
        start.elapsed()
    );
    let articles = db.lock().unwrap().list_articles(Some(ids[0]), 10).unwrap();
    assert_eq!(articles[0].summary.as_deref(), Some("début"));
}

// --- Base bornée --------------------------------------------------------------

/// Flux de `n` entrées dont les identifiants dépendent du passage.
fn churning_feed(pass: usize, n: usize, etag: Option<&str>) -> Result<Conditional, NetError> {
    let items: String = (0..n)
        .map(|i| {
            format!(
                "<item><title>P{pass} {i}</title><guid isPermaLink=\"false\">{pass}-{i}</guid>\
                 <description>{}</description></item>",
                format!("texte {pass} {i} ").repeat(100)
            )
        })
        .collect();
    modified(
        &format!("<rss version=\"2.0\"><channel><title>B</title>{items}</channel></rss>"),
        etag,
    )
}

#[tokio::test]
async fn un_flux_qui_renouvelle_tout_a_chaque_passage_ne_fait_pas_grossir_la_base() {
    let passes = 60;
    let feeds = FakeFeeds::default().on(
        "https://a.fr/feed",
        (0..passes).map(|p| churning_feed(p, 500, None)).collect(),
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("base.db");
    let db = Mutex::new(Database::open(&path).unwrap());
    let id = db
        .lock()
        .unwrap()
        .insert_source(
            &NewSource {
                feed_url: "https://a.fr/feed".into(),
                site_url: None,
                title: "A".into(),
                category_id: None,
                link_selector: None,
            },
            NOW,
        )
        .unwrap();
    let cap = u64::from(MAX_ARTICLES_PER_SOURCE);
    let scheduler = Scheduler::default();
    let mut sizes = Vec::new();
    for pass in 0..passes {
        let now = NOW + pass as i64 * 1800;
        let report = run_pass(&scheduler, &feeds, &db, now, true, &no_event)
            .await
            .unwrap();
        let expected = if pass == 0 { 500 } else { MAX_NEW_PER_PASS };
        assert_eq!(report.new_articles, expected, "passage {pass}");
        let db = db.lock().unwrap();
        assert!(db.count_articles(Some(id)).unwrap() <= cap);
        sizes.push(db.size_bytes().unwrap());
    }
    let db = db.into_inner().unwrap();
    assert_eq!(db.count_articles(Some(id)).unwrap(), cap);
    assert_eq!(
        db.list_articles(None, 1).unwrap()[0].received_at,
        NOW + 59 * 1800
    );
    // Plafond atteint au passage 15 : ensuite, seules les traces s'ajoutent.
    let (full, last) = (sizes[20], sizes[passes - 1]);
    assert!(last < full + full / 4, "{full} puis {last} octets");
}

#[tokio::test]
async fn les_articles_au_dela_du_quota_arrivent_au_passage_suivant() {
    let feeds = FakeFeeds::default().on(
        "https://a.fr/feed",
        vec![
            churning_feed(0, 1, Some("e0")),
            churning_feed(1, MAX_NEW_PER_PASS + 20, Some("e1")),
        ],
    );
    let (db, ids) = db_with(&["https://a.fr/feed"]);
    let mut outcomes = Vec::new();
    for _ in 0..4 {
        outcomes.push(refresh_source(&feeds, &db, ids[0], NOW).await.outcome);
    }
    let updated = |new_articles| SourceOutcome::Updated { new_articles };
    // Le même contenu est relu tant que des articles attendent ; une fois tout
    // écrit, il ne l'est plus.
    assert_eq!(
        outcomes,
        [
            updated(1),
            updated(MAX_NEW_PER_PASS),
            updated(20),
            SourceOutcome::NotModified
        ]
    );
    let etags: Vec<_> = feeds.calls().into_iter().map(|(_, v)| v.etag).collect();
    assert_eq!(
        etags,
        [None, Some("e0".into()), None, Some("e1".into())],
        "pas de validateur tant que des articles attendent"
    );
}

#[tokio::test]
async fn le_nettoyage_tourne_une_fois_par_heure_ou_sur_demande() {
    let feeds = FakeFeeds::default();
    let (db, ids) = db_with(&["https://a.fr/feed"]);
    let scheduler = Scheduler::default();
    let count = || db.lock().unwrap().count_articles(None).unwrap();
    let add_old = |guid: &str| {
        let mut db = db.lock().unwrap();
        let article = NewArticle {
            guid: Some(guid.to_owned()),
            ..NewArticle::default()
        };
        db.insert_articles(ids[0], &[article], NOW - 400 * 86_400)
            .unwrap();
        db.record_fetch_success(ids[0], NOW, None).unwrap();
    };
    let pass = async |now: i64| {
        run_pass(&scheduler, &feeds, &db, now, false, &no_event).await;
    };

    add_old("a");
    pass(NOW).await;
    assert_eq!(count(), 0, "un non lu de plus de 180 jours est supprimé");
    add_old("b");
    pass(NOW + 60).await;
    assert_eq!(count(), 1, "pas à chaque tic");
    scheduler.purge_soon();
    pass(NOW + 120).await;
    assert_eq!(count(), 0, "réglages changés : tout de suite");
    add_old("c");
    pass(NOW - 60).await;
    assert_eq!(count(), 0, "horloge reculée");
    add_old("d");
    pass(NOW - 60 + PURGE_EVERY_SECS).await;
    assert_eq!(count(), 0, "une heure après");
}

#[test]
fn un_non_lu_n_est_jamais_supprime_plus_tot_qu_un_lu() {
    let days = |keep| {
        let limits = purge_limits(NOW, keep);
        [limits.read_before, limits.unread_before].map(|b| b.map(|b| (NOW - b) / 86_400))
    };
    assert_eq!(days(30), [Some(30), Some(180)]);
    assert_eq!(days(365), [Some(365), Some(365)]);
    assert_eq!(days(0), [None, None], "Toujours");
}

// --- Failles exploitées ---------------------------------------------------------

const GITHUB_RUST: &str =
    "https://api.github.com/advisories?type=reviewed&ecosystem=rust&sort=published&per_page=100";

fn kev_body(cves: &[&str]) -> String {
    let all: Vec<_> = cves
        .iter()
        .map(|c| serde_json::json!({ "cveID": c, "dateAdded": "2021-01-01" }))
        .collect();
    serde_json::json!({ "vulnerabilities": all }).to_string()
}

fn advisory_body(severity: &str, epss: f64) -> String {
    serde_json::json!([
        { "ghsa_id": "GHSA-1", "cve_id": "CVE-2026-1111", "summary": "Une faille",
          "description": "", "severity": severity, "epss": { "percentage": epss } },
        { "ghsa_id": "GHSA-2", "cve_id": "CVE-2026-2222", "summary": "Une autre" },
    ])
    .to_string()
}

fn exploited(db: &Mutex<Database>) -> Vec<String> {
    use crate::db::ArticleQuery;
    let db = lock(db);
    let only = db
        .list_articles_page(&ArticleQuery {
            exploited_only: true,
            limit: 100,
            ..ArticleQuery::default()
        })
        .unwrap();
    // Le filtre et la pastille doivent dire la même chose.
    let mut marked = db.list_articles(None, 100).unwrap();
    marked.retain(|a| a.exploited);
    assert_eq!(only, marked);
    let mut titles: Vec<String> = only.into_iter().map(|a| a.title).collect();
    titles.sort();
    titles
}

#[tokio::test]
async fn sans_source_de_vulnerabilites_le_catalogue_n_est_pas_demande() {
    let (db, _) = db_with(&["https://exemple.fr/feed"]);
    let net = FakeFeeds::default();
    refresh_exploited(&net, &db, NOW).await;
    assert!(net.calls().is_empty());
}

#[tokio::test]
async fn un_avis_recu_avant_devient_exploite_quand_le_catalogue_l_ajoute() {
    let (db, ids) = db_with(&[GITHUB_RUST]);
    let net = FakeFeeds::default()
        .on(
            GITHUB_RUST,
            vec![modified(&advisory_body("high", 0.1), None)],
        )
        .on(
            KEV_URL,
            vec![
                modified(&kev_body(&["CVE-2021-44228"]), Some("\"un\"")),
                modified(&kev_body(&["CVE-2026-1111"]), Some("\"deux\"")),
                Err(NetError::HttpStatus(500)),
            ],
        );
    let report = refresh_sources(&net, &db, ids.clone(), NOW).await;
    assert_eq!(report.new_articles, 2);
    assert!(exploited(&db).is_empty());

    // Trop tôt : le catalogue n'est pas redemandé.
    refresh_exploited(&net, &db, NOW + 3600).await;
    assert!(exploited(&db).is_empty());

    let later = NOW + EXPLOITED_EVERY_SECS;
    refresh_exploited(&net, &db, later).await;
    assert_eq!(exploited(&db), ["Une faille"]);
    let kev: Vec<_> = net
        .calls()
        .into_iter()
        .filter(|(u, _)| u == KEV_URL)
        .collect();
    assert_eq!(kev.len(), 2);
    assert_eq!(kev[1].1.etag.as_deref(), Some("\"un\""));

    // Un échec garde la liste, et on réessaie au bout d'une demi-heure.
    let failed = later + EXPLOITED_EVERY_SECS;
    refresh_exploited(&net, &db, failed).await;
    assert_eq!(exploited(&db), ["Une faille"]);
    let count = |net: &FakeFeeds| net.calls().iter().filter(|(u, _)| u == KEV_URL).count();
    refresh_exploited(&net, &db, failed + 29 * 60).await;
    assert_eq!(count(&net), 3);
    refresh_exploited(&net, &db, failed + 30 * 60).await;
    assert_eq!(count(&net), 4);

    // Supprimer la source emporte aussi les CVE citées.
    assert!(lock(&db).delete_source(ids[0]).unwrap());
    assert!(exploited(&db).is_empty());
}

#[tokio::test]
async fn un_catalogue_illisible_n_efface_pas_la_liste() {
    let (db, ids) = db_with(&[GITHUB_RUST]);
    let net = FakeFeeds::default()
        .on(
            GITHUB_RUST,
            vec![modified(&advisory_body("high", 0.1), None)],
        )
        .on(
            KEV_URL,
            vec![
                modified(&kev_body(&["CVE-2026-2222"]), None),
                modified("{\"vulnerabilities\":[]}", None),
            ],
        );
    refresh_sources(&net, &db, ids, NOW).await;
    refresh_exploited(&net, &db, NOW + EXPLOITED_EVERY_SECS).await;
    assert_eq!(exploited(&db), ["Une autre"]);
}

#[tokio::test]
async fn un_score_revu_est_mis_a_jour_sans_toucher_a_l_etat_lu() {
    use crate::kinds::vulns::Severity;
    let (db, ids) = db_with(&[GITHUB_RUST]);
    let net = FakeFeeds::default().on(
        GITHUB_RUST,
        vec![
            modified(&advisory_body("medium", 0.1), None),
            modified(&advisory_body("critical", 0.9), None),
        ],
    );
    let get = || {
        let all = lock(&db).list_articles(None, 10).unwrap();
        all.into_iter().find(|a| a.title == "Une faille").unwrap()
    };
    refresh_sources(&net, &db, ids.clone(), NOW).await;
    let before = get();
    assert_eq!(
        (before.severity, before.epss),
        (Some(Severity::Medium), Some(0.1))
    );
    lock(&db).set_read(before.id, true, NOW).unwrap();
    let report = refresh_sources(&net, &db, ids, NOW + 1).await;
    assert_eq!(report.new_articles, 0);
    let after = get();
    assert_eq!(
        (after.severity, after.epss),
        (Some(Severity::Critical), Some(0.9))
    );
    assert!(after.is_read);
}

// --- Produits surveillés ----------------------------------------------------------

fn tar_advisory(range: &str) -> String {
    serde_json::json!([{ "ghsa_id": "GHSA-tar", "summary": "Une faille dans une archive",
        "severity": "high", "vulnerabilities": [{
            "package": { "ecosystem": "rust", "name": "tar" },
            "vulnerable_version_range": range, "first_patched_version": null }] }])
    .to_string()
}

fn import(db: &Mutex<Database>, purls: &[&str]) {
    let components: Vec<_> = purls
        .iter()
        .map(|p| serde_json::json!({ "name": "x", "purl": p }))
        .collect();
    let body = serde_json::json!({ "bomFormat": "CycloneDX", "components": components,
        "metadata": { "component": { "name": "Tayori" } } });
    let sbom = crate::products::sbom::parse(body.to_string().as_bytes()).unwrap();
    crate::products::save_sbom(&mut lock(db), &sbom, None, None, NOW).unwrap();
}

/// Produits cités par article, en vérifiant que le filtre dit la même chose.
fn touched(db: &Mutex<Database>) -> Vec<Vec<String>> {
    use crate::db::ArticleQuery;
    let db = lock(db);
    let only = db
        .list_articles_page(&ArticleQuery {
            products_only: true,
            limit: 100,
            ..ArticleQuery::default()
        })
        .unwrap();
    let mut marked = db.list_articles(None, 100).unwrap();
    marked.retain(|a| !a.products.is_empty());
    assert_eq!(only, marked);
    only.into_iter().map(|a| a.products).collect()
}

#[tokio::test]
async fn un_avis_sur_une_dependance_du_sbom_declenche_une_notification() {
    use crate::alerts::Watcher;
    for (version, announced) in [("7.5.2", true), ("8.0.0", false)] {
        let (db, ids) = db_with(&[GITHUB_RUST]);
        import(
            &db,
            &[&format!("pkg:cargo/tar@{version}"), "pkg:npm/autre@1.0.0"],
        );
        let net =
            FakeFeeds::default().on(GITHUB_RUST, vec![modified(&tar_advisory("< 8.0.0"), None)]);
        let watcher = Watcher::default();
        watcher.start(&db);
        refresh_sources(&net, &db, ids, NOW).await;
        let notice = watcher.finish(&db);
        assert_eq!(notice.is_some(), announced);
        if let Some(notice) = notice {
            assert_eq!(notice.title, "Vos produits : tar 7.5.2 (Tayori)");
            assert_eq!(notice.body, "Une faille dans une archive");
            assert_eq!(touched(&db), [["tar 7.5.2 (Tayori)"]]);
        } else {
            assert!(touched(&db).is_empty());
        }
    }
}

#[tokio::test]
async fn les_notifications_des_produits_se_coupent() {
    use crate::alerts::Watcher;
    let (db, ids) = db_with(&[GITHUB_RUST]);
    import(&db, &["pkg:cargo/tar@7.5.2"]);
    lock(&db).set_products_notify(false).unwrap();
    let net = FakeFeeds::default().on(GITHUB_RUST, vec![modified(&tar_advisory("< 8.0.0"), None)]);
    let watcher = Watcher::default();
    watcher.start(&db);
    refresh_sources(&net, &db, ids, NOW).await;
    assert_eq!(watcher.finish(&db), None);
    assert_eq!(touched(&db).len(), 1, "l'article reste mis en avant");
}

#[tokio::test]
async fn un_avis_deja_recu_suit_le_sbom_et_la_plage_revue() {
    let (db, ids) = db_with(&[GITHUB_RUST]);
    let net = FakeFeeds::default().on(
        GITHUB_RUST,
        vec![
            modified(&tar_advisory("< 7.0.0"), None),
            modified(&tar_advisory("< 8.0.0"), None),
        ],
    );
    refresh_sources(&net, &db, ids.clone(), NOW).await;
    import(&db, &["pkg:cargo/tar@7.5.2"]);
    assert!(touched(&db).is_empty());
    refresh_sources(&net, &db, ids, NOW + 1).await;
    assert_eq!(touched(&db).len(), 1);
    let project = lock(&db).watchlist().unwrap().projects[0].id;
    assert!(lock(&db).delete_project(project).unwrap());
    assert!(touched(&db).is_empty());
}

#[tokio::test]
async fn un_nom_de_produit_vaut_pour_les_avis_et_pas_pour_l_actualite() {
    const CERTFR: &str = crate::kinds::vulns::CERTFR_AVIS_URL;
    const BLOG: &str = "https://exemple.fr/feed";
    let rss = |id: &str| {
        format!(
            "<rss version=\"2.0\"><channel><title>t</title><item><title>Multiples vulnérabilités \
             dans MariaDB</title><guid>{id}</guid></item></channel></rss>"
        )
    };
    let (db, ids) = db_with(&[CERTFR, BLOG, GITHUB_RUST]);
    let net = FakeFeeds::default()
        .on(CERTFR, vec![modified(&rss("avis"), None)])
        .on(BLOG, vec![modified(&rss("blog"), None)])
        .on(GITHUB_RUST, vec![modified(&tar_advisory("< 8.0.0"), None)]);
    refresh_sources(&net, &db, ids, NOW).await;
    assert!(lock(&db).add_product("MariaDB").unwrap());
    assert!(!lock(&db).add_product("mariadb").unwrap(), "déjà là");
    assert_eq!(touched(&db), [["MariaDB"]]);
    // Un nom de paquet suffit, sans version.
    assert!(lock(&db).add_product("Tar").unwrap());
    assert_eq!(touched(&db).len(), 2);
}

#[test]
fn les_avis_github_manquants_sont_signales() {
    let (db, _) = db_with(&[GITHUB_RUST]);
    import(&db, &["pkg:cargo/tar@7.5.2", "pkg:npm/autre@1.0.0"]);
    assert_eq!(lock(&db).watchlist().unwrap().missing_ecosystems, ["npm"]);
}

// --- Sources déplacées ----------------------------------------------------------

fn moved_to(db: &Mutex<Database>, id: i64) -> Option<String> {
    lock(db).get_source(id).unwrap().unwrap().moved_to
}

#[tokio::test]
async fn la_nouvelle_adresse_est_notee_puis_oubliee_si_le_site_revient() {
    let feed = "https://exemple.fr/feed";
    let there = "https://ailleurs.fr/feed";
    let (db, ids) = db_with(&[feed]);
    let same = Ok(Conditional::NotModified { moved_to: None });
    let net = FakeFeeds::default().on(
        feed,
        vec![
            moved(modified(RSS, None), Some(there)),
            // En échec, ce qu'on savait reste vrai.
            Err(NetError::Timeout),
            moved(same.clone(), None),
            moved(same, Some(there)),
            // Une page qui n'est pas un flux ne fait pas une nouvelle adresse.
            moved(modified("<html>", None), Some("https://parking.fr/")),
            moved(modified(RSS, None), Some(feed)),
        ],
    );
    let mut seen = Vec::new();
    for pass in 0..6 {
        refresh_source(&net, &db, ids[0], NOW + pass).await;
        seen.push(moved_to(&db, ids[0]));
    }
    let there = Some(there.to_owned());
    assert_eq!(
        seen,
        [
            there.clone(),
            there.clone(),
            None,
            there.clone(),
            there,
            None
        ]
    );
}

#[tokio::test]
async fn une_base_de_vulnerabilites_garde_son_adresse() {
    let feed = crate::kinds::vulns::CERTFR_AVIS_URL;
    let (db, ids) = db_with(&[feed]);
    let net = FakeFeeds::default().on(
        feed,
        vec![moved(modified(RSS, None), Some("https://ailleurs.fr/"))],
    );
    let report = refresh_source(&net, &db, ids[0], NOW).await;
    assert!(matches!(report.outcome, SourceOutcome::Updated { .. }));
    assert_eq!(moved_to(&db, ids[0]), None);
}

// --- Règles de tri ----------------------------------------------------------------

#[tokio::test]
async fn une_actualisation_applique_les_regles() {
    use crate::alerts::rules::Rule;
    let feed = "https://exemple.fr/feed";
    let (db, ids) = db_with(&[feed]);
    let rule = Rule {
        source_id: Some(ids[0]),
        mark_read: true,
        keep: true,
        ..Rule::default()
    };
    lock(&db).insert_rule(&rule).unwrap();
    let net = FakeFeeds::default().on(feed, vec![modified(RSS, None)]);
    refresh_source(&net, &db, ids[0], NOW).await;
    let articles = lock(&db).list_articles(None, 10).unwrap();
    assert!(!articles.is_empty());
    assert!(articles.iter().all(|a| a.is_read && a.is_kept));
}

// --- Flux en HTTP : une réponse injectée n'a pas d'effet durable (TAY-47) --------

#[tokio::test]
async fn une_redirection_injectee_une_fois_sur_un_flux_http_n_est_jamais_proposee() {
    let feed = "http://exemple.fr/feed";
    let pirate = "http://pirate.fr/feed";
    let (db, ids) = db_with(&[feed]);
    let same = || Ok(Conditional::NotModified { moved_to: None });
    let net = FakeFeeds::default().on(
        feed,
        vec![
            moved(modified(RSS, None), Some(pirate)),
            moved(same(), None),
            // Revue le lendemain, puis encore après : seulement alors proposée.
            moved(same(), Some(pirate)),
            moved(same(), Some(pirate)),
            moved(same(), Some(pirate)),
        ],
    );
    let day = crate::db::MOVE_CONFIRM_SECS;
    let mut seen = Vec::new();
    for at in [NOW, NOW + 60, NOW + day, NOW + day + 60, NOW + 2 * day + 60] {
        refresh_source(&net, &db, ids[0], at).await;
        seen.push(moved_to(&db, ids[0]));
    }
    let pirate = Some(pirate.to_owned());
    assert_eq!(seen, [None, None, None, None, pirate]);
}

#[tokio::test]
async fn le_passage_en_https_sur_le_meme_site_est_propose_tout_de_suite() {
    let (db, ids) = db_with(&["http://exemple.fr/feed", "http://autre.fr/feed"]);
    let net = FakeFeeds::default()
        .on(
            "http://exemple.fr/feed",
            vec![moved(modified(RSS, None), Some("https://exemple.fr/feed"))],
        )
        .on(
            "http://autre.fr/feed",
            vec![moved(modified(RSS, None), Some("https://pirate.fr/feed"))],
        );
    refresh_all(&net, &db, NOW).await.unwrap();
    assert_eq!(
        moved_to(&db, ids[0]).as_deref(),
        Some("https://exemple.fr/feed")
    );
    assert_eq!(moved_to(&db, ids[1]), None, "un autre site, même en HTTPS");
}

#[tokio::test]
async fn retry_after_est_plafonne_pour_un_flux_http_et_l_actualisation_manuelle_passe_outre() {
    let week = 7 * 24 * 3600;
    let (db, ids) = db_with(&["http://a.fr/rss", "https://b.fr/rss"]);
    let net = FakeFeeds::default()
        .on(
            "http://a.fr/rss",
            vec![
                Err(NetError::RetryLater { after_secs: week }),
                modified(RSS, None),
            ],
        )
        .on(
            "https://b.fr/rss",
            vec![Err(NetError::RetryLater { after_secs: week })],
        );
    refresh_all(&net, &db, NOW).await.unwrap();
    let until = |id| {
        lock(&db)
            .fetch_state(id)
            .unwrap()
            .unwrap()
            .retry_after_until
    };
    let capped = i64::try_from(MAX_INSECURE_RETRY_AFTER_SECS).unwrap();
    assert_eq!(until(ids[0]), Some(NOW + capped));
    assert_eq!(until(ids[1]), Some(NOW + i64::try_from(week).unwrap()));

    // À la main : la source en HTTP est actualisée, celle en HTTPS attend.
    allow_manual_refresh(&db, None);
    let report = refresh_all(&net, &db, NOW + 60).await.unwrap();
    assert!(matches!(
        report.sources[0].outcome,
        SourceOutcome::Updated { new_articles: 2 }
    ));
    assert!(matches!(
        report.sources[1].outcome,
        SourceOutcome::Postponed { .. }
    ));
}

// --- Petites optimisations (TAY-61) ---------------------------------------------

#[tokio::test]
async fn une_seule_requete_a_la_fois_vers_un_meme_site() {
    let mut feeds: Vec<String> = (0..6)
        .map(|i| format!("https://www.youtube.com/feeds/videos.xml?channel_id=c{i}"))
        .collect();
    let (db, _) = db_with(&feeds.iter().map(String::as_str).collect::<Vec<_>>());
    let mut net = FakeFeeds {
        delay: Some(Duration::from_millis(20)),
        ..FakeFeeds::default()
    };
    for f in &feeds {
        net = net.on(f, vec![modified(RSS, None)]);
    }
    let report = refresh_all(&net, &db, NOW).await.unwrap();
    assert_eq!(report.sources.len(), 6);
    assert_eq!(report.failed, 0);
    assert_eq!(
        net.max_in_flight.load(Ordering::SeqCst),
        1,
        "l'une après l'autre"
    );

    // D'autres sites, eux, partent en même temps que celui-là.
    feeds.extend((0..3).map(|i| format!("https://s{i}.fr/rss")));
    let (db, _) = db_with(&feeds.iter().map(String::as_str).collect::<Vec<_>>());
    let net = feeds.iter().fold(
        FakeFeeds {
            delay: Some(Duration::from_millis(20)),
            ..FakeFeeds::default()
        },
        |net, f| net.on(f, vec![modified(RSS, None)]),
    );
    assert_eq!(refresh_all(&net, &db, NOW).await.unwrap().sources.len(), 9);
    assert!(net.max_in_flight.load(Ordering::SeqCst) > 1);
}

#[test]
fn le_planificateur_dort_jusqu_a_la_prochaine_echeance() {
    use super::scheduler::{MAX_SLEEP, Scheduler, TICK, sleep_for};
    let (db, ids) = db_with(&["https://a.fr/rss"]);
    let scheduler = Scheduler::default();
    // Jamais lue : due tout de suite, mais pas plus d'un passage par tic.
    assert_eq!(sleep_for(&scheduler, &db, NOW), TICK);
    // Lue à l'instant, toutes les 30 min, nettoyage à faire : un tic.
    lock(&db).record_fetch_success(ids[0], NOW, None).unwrap();
    lock(&db).set_source_interval(ids[0], Some(30)).unwrap();
    assert_eq!(sleep_for(&scheduler, &db, NOW), TICK);
    // Nettoyage fait : on dort jusqu'à la source, borné par `MAX_SLEEP`.
    let wake = |db: &Mutex<Database>| sleep_for(&scheduler, db, NOW);
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(scheduler::run_pass(
            &scheduler,
            &FakeFeeds::default(),
            &db,
            NOW,
            false,
            &no_event,
        ));
    assert_eq!(wake(&db), MAX_SLEEP);
    lock(&db).set_source_interval(ids[0], Some(10)).unwrap();
    assert_eq!(wake(&db), Duration::from_secs(10 * 60));
    // Hors ligne : un tic, pour voir revenir le réseau.
    scheduler.set_online(false);
    assert_eq!(wake(&db), TICK);
}
