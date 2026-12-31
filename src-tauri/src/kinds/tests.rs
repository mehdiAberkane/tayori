use std::collections::HashMap;
use std::sync::Mutex;

use url::Url;

use super::page::{self, MAX_PAGE_LINKS, MAX_SELECTOR_CHARS, PREVIEW_LINKS, PageError};
use super::youtube::{self, Lookup};
use super::*;
use super::{forge, social};
use crate::feeds::{DiscoverError, discover};
use crate::net::{AddressPolicy, Fetch, Fetched, NetError};

const POLICY: AddressPolicy = AddressPolicy {
    allow_loopback: false,
};

fn url(s: &str) -> Url {
    Url::parse(s).unwrap()
}

/// Page d'exemple enregistrée : la liste des billets d'un blog sans flux.
const BLOG: &str = r#"<!doctype html><html><head>
  <title>Le blog &amp; ses notes</title>
  <base href="https://blog.exemple.fr/billets/">
</head><body>
  <nav><a href="/">Accueil</a> <a href="/a-propos">À propos</a></nav>
  <main>
    <article class="billet">
      <h2><a href="premier-billet">Premier <em>billet</em></a></h2>
      <p>Résumé un</p>
    </article>
    <article class="billet">
      <h2><a href="https://blog.exemple.fr/billets/second#commentaires">
        Second <script>alert("piège")</script>billet
      </a></h2>
    </article>
    <article class="billet">
      <h2><a href="javascript:alert(1)">Lien piégé</a></h2>
    </article>
    <article class="billet">
      <h2><a href="premier-billet#suite">Premier billet (doublon)</a></h2>
    </article>
    <article class="billet">
      <h2><a href="troisieme" title="Troisième billet"><img src="t.png"></a></h2>
    </article>
    <article class="billet">
      <h2><a href="quatrieme"></a></h2>
    </article>
    <article class="billet"><h2>Sans lien</h2></article>
    <article class="billet"><h2><a href="https://blog.exemple.fr/billets/">Ici</a></h2></article>
  </main>
</body></html>"#;

/// La même page après une refonte : plus aucun `article.billet`.
const BLOG_REFAIT: &str = r#"<html><head><title>Le blog</title></head><body>
  <div class="carte"><a href="/2026/premier">Premier billet</a></div>
</body></html>"#;

const RSS: &str = r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Flux</title>
  <item><title>Un</title><guid>1</guid></item></channel></rss>"#;

/// Faux réseau : chaque adresse connue rend un contenu (après une éventuelle
/// redirection) ; les autres, une 404. Garde les adresses demandées.
#[derive(Default)]
struct FakeNet {
    pages: HashMap<String, (String, String)>,
    asked: Mutex<Vec<String>>,
}

impl FakeNet {
    fn with(self, asked: &str, body: &str) -> Self {
        self.redirect(asked, asked, body)
    }

    fn redirect(mut self, asked: &str, final_url: &str, body: &str) -> Self {
        self.pages
            .insert(asked.to_owned(), (final_url.to_owned(), body.to_owned()));
        self
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Fetch for FakeNet {
    async fn fetch(&self, u: &Url, max_bytes: usize) -> Result<Fetched, NetError> {
        self.asked.lock().unwrap().push(u.to_string());
        let (final_url, body) = self
            .pages
            .get(u.as_str())
            .ok_or(NetError::HttpStatus(404))?;
        if body.len() > max_bytes {
            return Err(NetError::TooLarge { max_bytes });
        }
        Ok(Fetched {
            url: url(final_url),
            content_type: None,
            body: body.as_bytes().to_vec(),
            validators: Default::default(),
            moved_to: None,
        })
    }
}

// --- Page suivie : sélecteur ----------------------------------------------------

#[test]
fn un_selecteur_est_verifie_et_nettoye() {
    assert_eq!(
        page::validate_selector("  article h2 a  ").unwrap(),
        "article h2 a"
    );
    assert_eq!(
        page::validate_selector("   "),
        Err(PageError::EmptySelector)
    );
    assert_eq!(
        page::validate_selector("h2 >> a"),
        Err(PageError::InvalidSelector)
    );
    assert_eq!(
        page::validate_selector(&"a".repeat(MAX_SELECTOR_CHARS + 1)),
        Err(PageError::SelectorTooLong)
    );
    assert!(
        page::validate_selector("h2 >> a")
            .unwrap_err()
            .to_string()
            .contains("sélecteur CSS invalide")
    );
}

// --- Page suivie : liens -----------------------------------------------------------

#[test]
fn les_liens_d_une_page_sont_absolus_propres_et_sans_doublon() {
    let links = page::extract_links(
        BLOG,
        &url("https://blog.exemple.fr/billets/"),
        "article.billet h2 a",
    )
    .unwrap();
    let got: Vec<(&str, &str)> = links
        .iter()
        .map(|l| (l.url.as_str(), l.title.as_str()))
        .collect();
    assert_eq!(
        got,
        vec![
            // Relatif à <base>, texte des balises gardé sans elles.
            (
                "https://blog.exemple.fr/billets/premier-billet",
                "Premier billet"
            ),
            // Fragment retiré ; le texte du script n'entre pas dans le titre.
            ("https://blog.exemple.fr/billets/second", "Second billet"),
            // Sans texte : l'attribut title.
            (
                "https://blog.exemple.fr/billets/troisieme",
                "Troisième billet"
            ),
            // Ni texte ni attribut : l'adresse.
            (
                "https://blog.exemple.fr/billets/quatrieme",
                "https://blog.exemple.fr/billets/quatrieme"
            ),
        ]
    );
}

#[test]
fn un_selecteur_sur_un_bloc_prend_le_premier_lien_qu_il_contient() {
    let links = page::extract_links(
        BLOG,
        &url("https://blog.exemple.fr/billets/"),
        "article.billet",
    )
    .unwrap();
    assert_eq!(
        links[0].url,
        "https://blog.exemple.fr/billets/premier-billet"
    );
    // Le titre est le texte visible du bloc entier.
    assert_eq!(links[0].title, "Premier billet Résumé un");
    assert_eq!(links.len(), 4);
}

#[test]
fn le_nombre_de_liens_gardes_est_borne() {
    let mut html = String::from("<ul>");
    for i in 0..(MAX_PAGE_LINKS + 20) {
        html.push_str(&format!("<li><a href=\"/{i}\">{i}</a></li>"));
    }
    html.push_str("</ul>");
    let links = page::extract_links(&html, &url("https://exemple.fr/"), "li a").unwrap();
    assert_eq!(links.len(), MAX_PAGE_LINKS);
}

#[test]
fn une_page_suivie_donne_un_article_par_lien() {
    let articles = page::parse_articles(
        BLOG.as_bytes(),
        &url("https://blog.exemple.fr/billets/"),
        "article.billet h2 a",
    )
    .unwrap();
    assert_eq!(articles.len(), 4);
    let first = &articles[0];
    assert_eq!(
        first.guid.as_deref(),
        Some("https://blog.exemple.fr/billets/premier-billet")
    );
    assert_eq!(first.url, first.guid);
    assert_eq!(first.title, "Premier billet");
    assert_eq!(first.summary, None);
    assert_eq!(first.content, None);
    assert_eq!(first.published_at, None);
}

#[test]
fn une_page_dont_la_structure_change_donne_une_erreur_lisible() {
    let err = page::parse_articles(
        BLOG_REFAIT.as_bytes(),
        &url("https://blog.exemple.fr/billets/"),
        "article.billet h2 a",
    )
    .unwrap_err();
    assert_eq!(
        err,
        PageError::NoLinks {
            selector: "article.billet h2 a".to_owned()
        }
    );
    let message = err.to_string();
    assert!(message.contains("article.billet h2 a"), "{message}");
    assert!(
        message.contains("structure de la page a peut-être changé"),
        "{message}"
    );
}

// --- Page suivie : aperçu ----------------------------------------------------------

#[tokio::test]
async fn l_apercu_d_une_page_montre_ses_premiers_liens() {
    let mut html = String::from("<title> Mes <b>actus</b> </title>");
    for i in 0..15 {
        html.push_str(&format!(
            "<p class=t><a href=\"/a/{i}\">Article {i}</a></p>"
        ));
    }
    let net = FakeNet::default().redirect(
        "https://exemple.fr/actus",
        "https://www.exemple.fr/actus",
        &html,
    );
    let preview = page::preview(&net, "exemple.fr/actus", " p.t a ", POLICY)
        .await
        .unwrap();
    assert_eq!(preview.page_url, "https://www.exemple.fr/actus");
    assert_eq!(preview.title, "Mes actus");
    assert_eq!(preview.total, 15);
    assert_eq!(preview.links.len(), PREVIEW_LINKS);
    // Relatif à l'adresse finale, après redirection.
    assert_eq!(preview.links[0].url, "https://www.exemple.fr/a/0");
}

#[tokio::test]
async fn l_apercu_refuse_un_flux_une_page_sans_lien_et_un_mauvais_selecteur() {
    let net = FakeNet::default()
        .with("https://exemple.fr/feed", RSS)
        .with("https://exemple.fr/", BLOG_REFAIT);
    assert_eq!(
        page::preview(&net, "https://exemple.fr/feed", "a", POLICY).await,
        Err(PageError::IsAFeed)
    );
    assert_eq!(
        page::preview(&net, "https://exemple.fr/", "article a", POLICY).await,
        Err(PageError::NoLinks {
            selector: "article a".to_owned()
        })
    );
    // Le sélecteur est vérifié avant toute requête.
    let asked_before = net.asked().len();
    assert_eq!(
        page::preview(&net, "https://exemple.fr/", "a[", POLICY).await,
        Err(PageError::InvalidSelector)
    );
    assert_eq!(net.asked().len(), asked_before);
}

#[tokio::test]
async fn l_apercu_refuse_les_adresses_internes_sans_requete() {
    let net = FakeNet::default();
    for address in [
        "http://192.168.1.10/",
        "http://localhost/",
        "file:///etc/passwd",
    ] {
        let err = page::preview(&net, address, "a", POLICY).await.unwrap_err();
        assert!(matches!(err, PageError::Net(_)), "{address} : {err:?}");
    }
    assert!(net.asked().is_empty());
}

// --- Type de source ----------------------------------------------------------------

#[test]
fn le_type_d_une_source_se_lit_dans_la_base() {
    assert_eq!(
        SourceKind::from_db(FEED, None, "https://exemple.fr/feed"),
        Ok(SourceKind::Feed)
    );
    assert_eq!(
        SourceKind::from_db(PAGE, Some("h2 a"), "https://exemple.fr"),
        Ok(SourceKind::Page {
            selector: "h2 a".to_owned()
        })
    );
    assert!(SourceKind::from_db(PAGE, None, "https://exemple.fr").is_err());
    assert!(SourceKind::from_db("autre", None, "https://exemple.fr").is_err());
}

#[test]
fn chaque_type_a_ses_limites() {
    let page = SourceKind::Page {
        selector: "a".to_owned(),
    };
    assert_eq!(SourceKind::Feed.max_bytes(), crate::feeds::MAX_FEED_BYTES);
    assert_eq!(page.max_bytes(), crate::feeds::MAX_PAGE_BYTES);
    assert_eq!(
        SourceKind::Feed.min_interval_minutes(),
        crate::refresh::schedule::MIN_INTERVAL_MINUTES
    );
    assert_eq!(page.min_interval_minutes(), PAGE_MIN_INTERVAL_MINUTES);
    const { assert!(PAGE_MIN_INTERVAL_MINUTES > crate::refresh::schedule::MIN_INTERVAL_MINUTES) };
}

#[test]
fn chaque_type_donne_ses_articles_par_la_meme_interface() {
    let feed = SourceKind::Feed
        .articles(RSS.as_bytes(), &url("https://exemple.fr/feed"), 0)
        .unwrap();
    assert_eq!(feed.len(), 1);
    let page = SourceKind::Page {
        selector: "article.billet h2 a".to_owned(),
    };
    assert_eq!(
        page.articles(BLOG.as_bytes(), &url("https://blog.exemple.fr/billets/"), 0)
            .unwrap()
            .len(),
        4
    );
    assert!(
        page.articles(BLOG_REFAIT.as_bytes(), &url("https://blog.exemple.fr/"), 0)
            .unwrap_err()
            .contains("aucun lien d'article")
    );
    assert!(
        SourceKind::Feed
            .articles(b"<html></html>", &url("https://exemple.fr/"), 0)
            .is_err()
    );
}

// --- YouTube : adresses ------------------------------------------------------------

const CHANNEL_ID: &str = "UCabcdefghijklmnopqrstuv";

fn feed_for(param: &str, value: &str) -> Lookup {
    Lookup::Feed(url(&format!(
        "https://www.youtube.com/feeds/videos.xml?{param}={value}"
    )))
}

#[test]
fn une_adresse_de_chaine_donne_directement_son_flux() {
    for input in [
        format!("https://www.youtube.com/channel/{CHANNEL_ID}"),
        format!("youtube.com/channel/{CHANNEL_ID}/videos"),
        format!("https://m.youtube.com/channel/{CHANNEL_ID}?si=x"),
    ] {
        assert_eq!(
            youtube::lookup(&input),
            feed_for("channel_id", CHANNEL_ID),
            "{input}"
        );
    }
    assert_eq!(
        youtube::lookup("https://www.youtube.com/user/AncienNom"),
        feed_for("user", "AncienNom")
    );
    assert_eq!(
        youtube::lookup("https://www.youtube.com/playlist?list=PLabc_123-x"),
        feed_for("playlist_id", "PLabc_123-x")
    );
}

#[test]
fn un_pseudo_demande_de_lire_la_page_de_la_chaine() {
    let page = |s: &str| Lookup::ChannelPage(url(s));
    assert_eq!(
        youtube::lookup("@MaChaine"),
        page("https://www.youtube.com/@MaChaine")
    );
    assert_eq!(
        youtube::lookup("https://www.youtube.com/@MaChaine/videos"),
        page("https://www.youtube.com/@MaChaine")
    );
    assert_eq!(
        youtube::lookup("youtube.com/c/AutreNom"),
        page("https://www.youtube.com/c/AutreNom")
    );
}

#[test]
fn le_reste_n_est_pas_une_chaine_youtube() {
    for input in [
        "https://exemple.fr/@pseudo",
        "https://www.youtube.com/watch?v=abc",
        "https://www.youtube.com/channel/pas-un-id",
        "https://www.youtube.com/feeds/videos.xml?channel_id=UCabcdefghijklmnopqrstuv",
        "https://youtu.be/abc",
        "https://www.youtube.com.exemple.fr/channel/UCabcdefghijklmnopqrstuv",
        "@pas un pseudo",
        "@",
        "ftp://www.youtube.com/@MaChaine",
        "https://www.youtube.com/playlist?list=<script>",
    ] {
        assert_eq!(youtube::lookup(input), Lookup::NotYouTube, "{input}");
    }
}

#[test]
fn l_identifiant_de_chaine_se_lit_dans_sa_page() {
    let page = url("https://www.youtube.com/@MaChaine");
    let par_flux = format!(
        r#"<link rel="alternate" type="application/rss+xml" title="RSS"
             href="https://www.youtube.com/feeds/videos.xml?channel_id={CHANNEL_ID}">"#
    );
    let par_canonique =
        format!(r#"<link rel="canonical" href="https://www.youtube.com/channel/{CHANNEL_ID}">"#);
    let par_meta = format!(r#"<meta itemprop="identifier" content="{CHANNEL_ID}">"#);
    for html in [par_flux, par_canonique, par_meta] {
        assert_eq!(
            youtube::channel_id_in(&html, &page).as_deref(),
            Some(CHANNEL_ID),
            "{html}"
        );
    }
    assert_eq!(youtube::channel_id_in("<title>Rien</title>", &page), None);
    assert_eq!(
        youtube::channel_id_in(
            r#"<meta itemprop="identifier" content="UC<script>">"#,
            &page
        ),
        None
    );
}

#[test]
fn la_page_de_consentement_est_reconnue() {
    assert!(youtube::is_consent_page(&url(
        "https://consent.youtube.com/m?continue=x"
    )));
    assert!(!youtube::is_consent_page(&url(
        "https://www.youtube.com/@MaChaine"
    )));
}

#[test]
fn une_video_se_reconnait_a_son_adresse() {
    for (address, expected) in [
        ("https://www.youtube.com/watch?v=abc", true),
        ("https://m.youtube.com/watch?t=3&v=abc", true),
        ("https://www.youtube.com/shorts/abc", true),
        ("https://www.youtube.com/live/abc", true),
        ("https://youtu.be/abc", true),
        ("https://www.youtube.com/watch", false),
        ("https://www.youtube.com/watch?v=", false),
        ("https://www.youtube.com/shorts/", false),
        ("https://www.youtube.com/@MaChaine", false),
        ("https://youtu.be/", false),
        ("https://exemple.fr/watch?v=abc", false),
        ("https://www.youtube.com.exemple.fr/watch?v=abc", false),
    ] {
        assert_eq!(youtube::is_video(&url(address)), expected, "{address}");
    }
}

// --- YouTube : recherche du flux -----------------------------------------------------

/// Flux d'une chaîne YouTube enregistré (forme réduite).
fn youtube_feed() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:yt="http://www.youtube.com/xml/schemas/2015">
  <title>Ma chaîne</title>
  <link rel="alternate" href="https://www.youtube.com/channel/{CHANNEL_ID}"/>
  <entry>
    <id>yt:video:abc</id><title>Nouvelle vidéo</title>
    <link rel="alternate" href="https://www.youtube.com/watch?v=abc"/>
    <published>2026-12-08T10:00:00+00:00</published>
  </entry>
</feed>"#
    )
}

fn youtube_feed_url() -> String {
    format!("https://www.youtube.com/feeds/videos.xml?channel_id={CHANNEL_ID}")
}

#[tokio::test]
async fn une_adresse_de_chaine_va_droit_au_flux() {
    let net = FakeNet::default().with(&youtube_feed_url(), &youtube_feed());
    let previews = discover(
        &net,
        &format!("https://www.youtube.com/channel/{CHANNEL_ID}"),
        POLICY,
    )
    .await
    .unwrap();
    assert_eq!(previews.len(), 1);
    assert_eq!(previews[0].feed_url, youtube_feed_url());
    assert_eq!(previews[0].title, "Ma chaîne");
    assert_eq!(previews[0].items[0].title, "Nouvelle vidéo");
    assert_eq!(net.asked(), vec![youtube_feed_url()]);
}

#[tokio::test]
async fn un_pseudo_passe_par_la_page_de_la_chaine() {
    let page =
        format!(r#"<link rel="canonical" href="https://www.youtube.com/channel/{CHANNEL_ID}">"#);
    let net = FakeNet::default()
        .with("https://www.youtube.com/@MaChaine", &page)
        .with(&youtube_feed_url(), &youtube_feed());
    let previews = discover(&net, "@MaChaine", POLICY).await.unwrap();
    assert_eq!(previews[0].feed_url, youtube_feed_url());
    assert_eq!(
        net.asked(),
        vec![
            "https://www.youtube.com/@MaChaine".to_owned(),
            youtube_feed_url()
        ]
    );
}

#[tokio::test]
async fn les_echecs_youtube_donnent_un_message_lisible() {
    let consent = FakeNet::default().redirect(
        "https://www.youtube.com/@MaChaine",
        "https://consent.youtube.com/m?continue=x",
        "<html>Avant d'accéder à YouTube</html>",
    );
    let err = discover(&consent, "@MaChaine", POLICY).await.unwrap_err();
    assert_eq!(err, DiscoverError::YouTubeConsent);
    assert!(err.to_string().contains("/channel/UC"));

    let sans_id = FakeNet::default().with("https://www.youtube.com/@MaChaine", "<title>?</title>");
    assert_eq!(
        discover(&sans_id, "@MaChaine", POLICY).await,
        Err(DiscoverError::YouTubeNoChannel)
    );

    // Chaîne inconnue : YouTube répond 404 sur le flux.
    let inconnue = FakeNet::default();
    assert_eq!(
        discover(
            &inconnue,
            &format!("youtube.com/channel/{CHANNEL_ID}"),
            POLICY
        )
        .await,
        Err(DiscoverError::YouTubeNoChannel)
    );
}

#[tokio::test]
async fn l_apercu_d_une_page_en_http_essaie_https_d_abord() {
    let html = r#"<title>Actus</title><p class=t><a href="/a/1">Un</a></p>"#;
    let net = FakeNet::default()
        .redirect("https://exemple.fr/actus", "https://exemple.fr/actus", html)
        .redirect("http://exemple.fr/actus", "http://exemple.fr/actus", html);
    let preview = page::preview(&net, "http://exemple.fr/actus", "p.t a", POLICY)
        .await
        .unwrap();
    assert_eq!(preview.page_url, "https://exemple.fr/actus");
    assert_eq!(preview.links[0].url, "https://exemple.fr/a/1");
}

// --- Comptes Mastodon et Bluesky ---------------------------------------------------

#[test]
fn un_pseudo_mastodon_ou_bluesky_mene_a_son_profil() {
    let profile = |input: &str| social::profile_url(input).map(String::from);
    for (input, expected) in [
        (
            " @Nom_1@mastodon.exemple ",
            "https://mastodon.exemple/@Nom_1",
        ),
        (
            "@Alice.bsky.social",
            "https://bsky.app/profile/alice.bsky.social",
        ),
    ] {
        assert_eq!(profile(input).as_deref(), Some(expected));
    }
    for input in [
        "@MaChaine",
        "@exemple.fr",
        "nom@exemple.fr",
        "@nom@localhost",
        "@nom@exemple.fr/chemin",
        "@nom@exemple.fr:8080",
        "@a@b@exemple.fr",
        "@@exemple.fr",
        "@.bsky.social.exemple.fr",
        "https://mastodon.exemple/@nom",
        "",
    ] {
        assert_eq!(profile(input), None, "{input}");
    }
}

/// Flux Mastodon enregistré (forme réduite) : les messages n'ont pas de titre.
const MASTODON: &str = r#"<rss version="2.0"><channel>
  <title>Nom</title><link>https://mastodon.exemple/@nom</link>
  <item><guid isPermaLink="true">https://mastodon.exemple/@nom/1</guid>
    <link>https://mastodon.exemple/@nom/1</link>
    <pubDate>Thu, 10 Dec 2026 13:56:30 +0000</pubDate>
    <description>&lt;p&gt;Une nouvelle version.&lt;/p&gt;&lt;p&gt;Elle corrige une faille.&lt;/p&gt;</description>
  </item>
</channel></rss>"#;

#[tokio::test]
async fn un_compte_mastodon_s_ajoute_par_son_pseudo() {
    let net = FakeNet::default()
        .with(
            "https://mastodon.exemple/@nom",
            r#"<link href="/@nom.rss" rel="alternate" type="application/rss+xml">"#,
        )
        .with("https://mastodon.exemple/@nom.rss", MASTODON);
    let previews = discover(&net, "@nom@mastodon.exemple", POLICY)
        .await
        .unwrap();
    assert_eq!(previews.len(), 1);
    assert_eq!(previews[0].feed_url, "https://mastodon.exemple/@nom.rss");
    assert_eq!(
        previews[0].items[0].title,
        "Une nouvelle version. Elle corrige une faille."
    );
}

#[tokio::test]
async fn un_pseudo_vers_une_adresse_interne_est_refuse() {
    let net = FakeNet::default();
    let result = discover(&net, "@nom@192.168.1.10", POLICY).await;
    assert!(matches!(result, Err(DiscoverError::Net(_))), "{result:?}");
    assert!(net.asked().is_empty());
}

// --- Dépôts ------------------------------------------------------------------------

fn forge_feeds(page: &str, declared: &[&str]) -> Vec<String> {
    let declared: Vec<Url> = declared.iter().map(|d| url(d)).collect();
    forge::feed_urls(&url(page), &declared)
        .into_iter()
        .map(String::from)
        .collect()
}

#[test]
fn un_depot_gitlab_propose_versions_etiquettes_et_commits() {
    let activity = "https://git.exemple.fr/outils/groupe/projet.atom";
    let repo = "https://git.exemple.fr/outils/groupe/projet";
    for page in [repo.to_owned(), format!("{repo}/?ref=x#lisez-moi")] {
        assert_eq!(
            forge_feeds(&page, &[activity]),
            [
                format!("{repo}/-/releases.atom"),
                format!("{repo}/-/tags?format=atom"),
                format!("{repo}/-/commits/HEAD?format=atom"),
                activity.to_owned(),
            ]
        );
    }
    // La page des versions déclare déjà le bon flux.
    let releases = format!("{repo}/-/releases.atom");
    assert!(forge_feeds(&format!("{repo}/-/releases"), &[&releases]).is_empty());
}

#[test]
fn une_page_forgejo_propose_le_flux_qui_lui_correspond() {
    let repo = "https://codeberg.org/compte/depot";
    let declared = [&*format!("{repo}.atom"), &*format!("{repo}.rss")].map(str::to_owned);
    let declared = [declared[0].as_str(), declared[1].as_str()];
    let rss = format!("{repo}.rss");
    for (page, expected) in [
        ("", vec!["/releases.rss", "/tags.rss"]),
        ("/releases", vec!["/releases.rss"]),
        ("/releases/tag/v1", vec!["/releases.rss"]),
        ("/tags", vec!["/tags.rss"]),
        ("/commits/branch/v1/main", vec!["/rss/branch/v1/main"]),
        ("/src/branch/main/a.txt", vec!["/rss/branch/main/a.txt"]),
        ("/issues", vec![]),
    ] {
        let mut expected: Vec<String> = expected.iter().map(|e| format!("{repo}{e}")).collect();
        expected.push(rss.clone());
        assert_eq!(forge_feeds(&format!("{repo}{page}"), &declared), expected);
    }
    // Page remplacée par une vérification anti-robots : l'adresse suffit.
    assert_eq!(
        forge_feeds(&format!("{repo}/commits/branch/main"), &[]),
        [format!("{repo}/rss/branch/main")]
    );
}

#[test]
fn ce_qui_n_est_pas_un_depot_est_laisse_tel_quel() {
    for (page, declared) in [
        (
            "https://exemple.fr/blog",
            vec!["https://exemple.fr/blog.atom"],
        ),
        (
            "https://exemple.fr/a/b",
            vec!["https://ailleurs.fr/a/b.atom"],
        ),
        (
            "https://exemple.fr/a/bcd",
            vec!["https://exemple.fr/a/b.atom"],
        ),
        ("https://exemple.fr/a/b", vec!["https://exemple.fr/feed/"]),
        ("https://exemple.fr/a/b", vec![]),
        ("https://exemple.fr/", vec![]),
    ] {
        assert!(forge_feeds(page, &declared).is_empty(), "{page}");
    }
}

fn rss_with(title: &str, link: &str) -> String {
    format!(
        "<rss version=\"2.0\"><channel><title>{title}</title><link>{link}</link>\
         <item><guid>1</guid><title>v1</title></item></channel></rss>"
    )
}

#[tokio::test]
async fn un_depot_qui_repond_par_ses_commits_propose_aussi_ses_versions() {
    let repo = "https://codeberg.org/compte/depot";
    let net = FakeNet::default()
        .with(repo, &rss_with("Commits", &format!("{repo}/branch/main")))
        .with(&format!("{repo}/releases.rss"), &rss_with("Versions", repo));
    let previews = discover(&net, repo, POLICY).await.unwrap();
    let titles: Vec<_> = previews.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(titles, ["Versions", "Commits"]);

    // Le flux d'un blog ne déclenche aucune autre requête.
    let blog = "https://exemple.fr/blog/feed";
    let net = FakeNet::default().with(blog, &rss_with("Blog", "https://exemple.fr/blog"));
    assert_eq!(discover(&net, blog, POLICY).await.unwrap().len(), 1);
    assert_eq!(net.asked(), [blog]);
}
