use std::collections::HashMap;
use std::sync::Mutex;

use url::Url;

use super::*;
use crate::net::Fetched;

const POLICY: AddressPolicy = AddressPolicy {
    allow_loopback: false,
};

const RSS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0"><channel>
  <title>Blog &amp; Cie</title>
  <link>https://exemple.fr/</link>
  <item><title>Ancien</title><guid>1</guid><pubDate>Mon, 01 Dec 2026 08:00:00 GMT</pubDate></item>
  <item><title>Le plus récent</title><guid>3</guid><pubDate>Fri, 05 Dec 2026 08:00:00 GMT</pubDate></item>
  <item><title><![CDATA[<b>Moyen</b> <script>alert(1)</script>]]></title><guid>2</guid><pubDate>Wed, 03 Dec 2026 08:00:00 GMT</pubDate></item>
  <item><title>Très ancien</title><guid>0</guid><pubDate>Sat, 01 Nov 2026 08:00:00 GMT</pubDate></item>
</channel></rss>"#;

const ATOM: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>Actus Atom</title>
  <link href="https://atom.exemple.fr/" rel="alternate"/>
  <link href="https://atom.exemple.fr/atom.xml" rel="self"/>
  <id>urn:atom</id><updated>2026-12-05T08:00:00Z</updated>
  <entry><title>Entrée</title><id>urn:1</id><updated>2026-12-05T08:00:00Z</updated></entry>
</feed>"#;

const JSON_FEED: &str = r#"{
  "version": "https://jsonfeed.org/version/1.1",
  "title": "Flux JSON",
  "home_page_url": "https://json.exemple.fr/",
  "items": [{"id": "1", "title": "Article JSON", "date_published": "2026-12-04T10:00:00Z"}]
}"#;

const PAGE_UN_FLUX: &str = r#"<!doctype html><html><head>
  <title>Site</title>
  <link rel="stylesheet" href="/style.css">
  <link rel="alternate" type="application/rss+xml" title="RSS" href="/flux.rss">
</head><body>Bonjour</body></html>"#;

const PAGE_PLUSIEURS: &str = r#"<html><head>
  <link rel="alternate" type="application/rss+xml" href="https://exemple.fr/flux.rss">
  <link rel="ALTERNATE" type="Application/Atom+XML" href="atom.xml">
  <link rel="alternate" type="application/rss+xml" href="/flux.rss">
  <link rel="alternate" type="text/html" hreflang="en" href="/en/">
  <link rel="alternate" type="application/rss+xml" href="javascript:alert(1)">
</head></html>"#;

const PAGE_SANS_FLUX: &str =
    "<html><head><title>Rien</title></head><body>Pas de flux</body></html>";

fn url(s: &str) -> Url {
    Url::parse(s).unwrap()
}

/// Faux réseau : chaque adresse connue rend un contenu ; les autres, une 404.
/// Garde la liste des adresses demandées.
#[derive(Default)]
struct FakeNet {
    pages: HashMap<String, (String, String)>,
    asked: Mutex<Vec<String>>,
}

impl FakeNet {
    fn with(mut self, asked_url: &str, body: &str) -> Self {
        self.pages.insert(
            asked_url.to_owned(),
            (asked_url.to_owned(), body.to_owned()),
        );
        self
    }

    /// L'adresse demandée redirige vers `final_url`.
    fn redirect(mut self, asked_url: &str, final_url: &str, body: &str) -> Self {
        self.pages.insert(
            asked_url.to_owned(),
            (final_url.to_owned(), body.to_owned()),
        );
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

// --- Analyse d'un flux --------------------------------------------------------

#[test]
fn l_apercu_d_un_flux_rss_donne_son_titre_et_ses_trois_derniers_articles() {
    let p = parse_preview(RSS.as_bytes(), &url("https://exemple.fr/feed")).unwrap();

    assert_eq!(p.title, "Blog & Cie");
    assert_eq!(p.site_url.as_deref(), Some("https://exemple.fr/"));
    let titres: Vec<_> = p.items.iter().map(|i| i.title.as_str()).collect();
    assert_eq!(titres, ["Le plus récent", "Moyen", "Ancien"]);
    assert!(p.items[0].published_at.is_some());
}

#[test]
fn le_html_d_un_titre_de_flux_est_reduit_a_du_texte() {
    let p = parse_preview(RSS.as_bytes(), &url("https://exemple.fr/feed")).unwrap();
    let moyen = &p.items[1].title;
    assert!(!moyen.contains('<'), "{moyen}");
    assert!(moyen.starts_with("Moyen"));
}

#[test]
fn les_flux_atom_et_json_sont_reconnus() {
    let atom = parse_preview(ATOM.as_bytes(), &url("https://atom.exemple.fr/atom.xml")).unwrap();
    assert_eq!(atom.title, "Actus Atom");
    assert_eq!(atom.site_url.as_deref(), Some("https://atom.exemple.fr/"));
    assert_eq!(atom.items[0].title, "Entrée");

    let json = parse_preview(
        JSON_FEED.as_bytes(),
        &url("https://json.exemple.fr/feed.json"),
    )
    .unwrap();
    assert_eq!(json.title, "Flux JSON");
    assert_eq!(json.items[0].title, "Article JSON");
}

#[test]
fn une_page_html_ou_un_flux_mal_forme_n_est_pas_un_flux() {
    let u = url("https://exemple.fr/");
    assert_eq!(parse_preview(PAGE_UN_FLUX.as_bytes(), &u), None);
    assert_eq!(parse_preview(b"<rss><channel><title>coup", &u), None);
    assert_eq!(parse_preview(b"", &u), None);
}

#[test]
fn les_entites_externes_ne_sont_pas_chargees() {
    let xxe = r#"<?xml version="1.0"?>
<!DOCTYPE rss [<!ENTITY secret SYSTEM "file:///etc/passwd">]>
<rss version="2.0"><channel><title>&secret;</title>
<item><title>a</title><guid>1</guid></item></channel></rss>"#;
    if let Some(p) = parse_preview(xxe.as_bytes(), &url("https://exemple.fr/feed")) {
        assert!(
            !p.title.contains("root:"),
            "contenu de fichier local lu : {}",
            p.title
        );
    }
}

#[test]
fn un_flux_sans_titre_prend_le_nom_du_site() {
    let rss = r#"<rss version="2.0"><channel><item><title>a</title><guid>1</guid></item></channel></rss>"#;
    let p = parse_preview(rss.as_bytes(), &url("https://sans-titre.fr/rss")).unwrap();
    assert_eq!(p.title, "sans-titre.fr");
}

#[test]
fn le_texte_nettoye_regroupe_les_espaces_et_est_borne() {
    assert_eq!(clean_text("  a \n\t b  "), "a b");
    assert_eq!(clean_text("<p>Un <em>titre</em></p>"), "Un titre");
    assert_eq!(clean_text(&"x".repeat(1000)).chars().count(), 300);
}

// --- Liens déclarés par une page ---------------------------------------------

#[test]
fn une_page_declare_un_flux() {
    let liens = find_feed_links(PAGE_UN_FLUX, &url("https://exemple.fr/blog/"));
    assert_eq!(liens, vec![url("https://exemple.fr/flux.rss")]);
}

#[test]
fn une_page_declare_plusieurs_flux_sans_doublon_ni_lien_dangereux() {
    let liens = find_feed_links(PAGE_PLUSIEURS, &url("https://exemple.fr/blog/"));
    assert_eq!(
        liens,
        vec![
            url("https://exemple.fr/flux.rss"),
            url("https://exemple.fr/blog/atom.xml"),
        ]
    );
}

#[test]
fn la_balise_base_de_la_page_est_respectee() {
    let html = r#"<html><head><base href="https://cdn.exemple.fr/sous/">
      <link rel="alternate" type="application/atom+xml" href="atom.xml"></head></html>"#;
    assert_eq!(
        find_feed_links(html, &url("https://exemple.fr/")),
        vec![url("https://cdn.exemple.fr/sous/atom.xml")]
    );
}

#[test]
fn une_page_sans_flux_ne_declare_rien() {
    assert!(find_feed_links(PAGE_SANS_FLUX, &url("https://exemple.fr/")).is_empty());
}

// --- Détection complète -------------------------------------------------------

#[tokio::test]
async fn l_adresse_d_un_flux_donne_directement_son_apercu() {
    let net = FakeNet::default().with("https://exemple.fr/feed", RSS);

    let r = discover(&net, "exemple.fr/feed", POLICY).await.unwrap();

    assert_eq!(r.len(), 1);
    assert_eq!(r[0].feed_url, "https://exemple.fr/feed");
    assert_eq!(net.asked(), ["https://exemple.fr/feed"]);
}

#[tokio::test]
async fn l_adresse_d_un_site_trouve_le_flux_declare() {
    let net = FakeNet::default()
        .with("https://exemple.fr/", PAGE_UN_FLUX)
        .with("https://exemple.fr/flux.rss", RSS);

    let r = discover(&net, "https://exemple.fr", POLICY).await.unwrap();

    assert_eq!(r.len(), 1);
    assert_eq!(r[0].feed_url, "https://exemple.fr/flux.rss");
    assert_eq!(r[0].title, "Blog & Cie");
}

#[tokio::test]
async fn plusieurs_flux_declares_sont_tous_proposes() {
    let net = FakeNet::default()
        .with("https://exemple.fr/blog/", PAGE_PLUSIEURS)
        .with("https://exemple.fr/flux.rss", RSS)
        .with("https://exemple.fr/blog/atom.xml", ATOM);

    let r = discover(&net, "https://exemple.fr/blog/", POLICY)
        .await
        .unwrap();

    let titres: Vec<_> = r.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(titres, ["Blog & Cie", "Actus Atom"]);
}

#[tokio::test]
async fn sans_flux_declare_les_emplacements_courants_sont_essayes() {
    let net = FakeNet::default()
        .with("https://exemple.fr/blog/", PAGE_SANS_FLUX)
        .with("https://exemple.fr/atom.xml", ATOM);

    let r = discover(&net, "https://exemple.fr/blog/", POLICY)
        .await
        .unwrap();

    assert_eq!(r.len(), 1);
    assert_eq!(r[0].feed_url, "https://exemple.fr/atom.xml");
    assert!(net.asked().contains(&"https://exemple.fr/feed".to_owned()));
}

#[tokio::test]
async fn sans_aucun_flux_une_erreur_claire_est_rendue() {
    let net = FakeNet::default().with("https://exemple.fr/", PAGE_SANS_FLUX);

    assert_eq!(
        discover(&net, "https://exemple.fr/", POLICY).await,
        Err(DiscoverError::NoFeedFound)
    );
}

#[tokio::test]
async fn les_liens_relatifs_suivent_l_adresse_finale_apres_redirection() {
    let net = FakeNet::default()
        .redirect(
            "https://exemple.fr/",
            "https://www.exemple.fr/",
            PAGE_UN_FLUX,
        )
        .with("https://www.exemple.fr/flux.rss", RSS);

    let r = discover(&net, "https://exemple.fr/", POLICY).await.unwrap();

    assert_eq!(r[0].feed_url, "https://www.exemple.fr/flux.rss");
}

#[tokio::test]
async fn une_adresse_interne_saisie_est_refusee_sans_requete() {
    let net = FakeNet::default();

    for interne in [
        "http://localhost:8080/feed",
        "http://192.168.1.1/",
        "http://[::1]/",
    ] {
        assert!(
            matches!(
                discover(&net, interne, POLICY).await,
                Err(DiscoverError::Net(NetError::BlockedAddress(_)))
            ),
            "{interne}"
        );
    }
    assert!(net.asked().is_empty(), "aucune requête envoyée");
}

#[tokio::test]
async fn un_flux_declare_vers_une_adresse_interne_n_est_jamais_visite() {
    let page = r#"<html><head>
      <link rel="alternate" type="application/rss+xml" href="http://10.0.0.1/feed">
      <link rel="alternate" type="application/rss+xml" href="http://localhost/feed">
      <link rel="alternate" type="application/rss+xml" href="https://exemple.fr/flux.rss">
    </head></html>"#;
    let net = FakeNet::default()
        .with("https://exemple.fr/", page)
        .with("https://exemple.fr/flux.rss", RSS);

    let r = discover(&net, "https://exemple.fr/", POLICY).await.unwrap();

    assert_eq!(r.len(), 1);
    assert_eq!(
        net.asked(),
        ["https://exemple.fr/", "https://exemple.fr/flux.rss"]
    );
}

#[tokio::test]
async fn un_flux_enorme_est_ignore() {
    let enorme = format!(
        "<rss version=\"2.0\"><channel><title>{}</title></channel></rss>",
        "x".repeat(MAX_FEED_BYTES)
    );
    let page = r#"<html><head><link rel="alternate" type="application/rss+xml" href="/gros.rss"></head></html>"#;
    let net = FakeNet::default()
        .with("https://exemple.fr/", page)
        .with("https://exemple.fr/gros.rss", &enorme);

    assert_eq!(
        discover(&net, "https://exemple.fr/", POLICY).await,
        Err(DiscoverError::NoFeedFound)
    );
}

#[test]
fn le_nettoyage_ne_coupe_pas_les_mots_et_ecarte_scripts_et_styles() {
    assert_eq!(clean_text("<b>Mo</b>yen"), "Moyen");
    assert_eq!(
        clean_text("A<script>alert(1)</script>B<style>p{}</style>C"),
        "ABC"
    );
}

// --- HTTP : HTTPS essayé d'abord ------------------------------------------------

#[tokio::test]
async fn une_adresse_en_http_est_d_abord_essayee_en_https() {
    let net = FakeNet::default()
        .with("https://exemple.fr/feed", RSS)
        .with("http://exemple.fr/feed", RSS);

    let r = discover(&net, "http://exemple.fr/feed", POLICY)
        .await
        .unwrap();

    assert_eq!(r[0].feed_url, "https://exemple.fr/feed");
    assert_eq!(net.asked(), ["https://exemple.fr/feed"]);
}

#[tokio::test]
async fn sans_https_l_adresse_en_http_est_gardee() {
    let net = FakeNet::default().with("http://exemple.fr/feed", RSS);

    let r = discover(&net, "http://exemple.fr:80/feed", POLICY)
        .await
        .unwrap();

    assert_eq!(r[0].feed_url, "http://exemple.fr/feed");
    assert_eq!(
        net.asked(),
        ["https://exemple.fr/feed", "http://exemple.fr/feed"]
    );
}

#[tokio::test]
async fn un_flux_declare_en_http_est_d_abord_essaye_en_https() {
    let page = r#"<html><head><link rel="alternate" type="application/rss+xml"
        href="http://exemple.fr/flux.rss"></head></html>"#;
    let net = FakeNet::default()
        .with("https://exemple.fr/", page)
        .with("https://exemple.fr/flux.rss", RSS)
        .with("http://exemple.fr/flux.rss", RSS);

    let r = discover(&net, "https://exemple.fr", POLICY).await.unwrap();

    assert_eq!(r.len(), 1);
    assert_eq!(r[0].feed_url, "https://exemple.fr/flux.rss");
    assert!(
        !net.asked()
            .contains(&"http://exemple.fr/flux.rss".to_owned())
    );
}

// --- Textes absents ou vides ------------------------------------------------------

/// GitLab écrit des textes vides, que la norme Atom n'interdit pas.
const GITLAB: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:media="http://search.yahoo.com/mrss/">
<title>projet tags</title><subtitle/><id>urn:x</id><updated>2026-11-26T13:44:02Z</updated>
<entry>
  <id>urn:x:1</id><link href="https://git.exemple.fr/a/b/-/tags/V1"/>
  <title>V1 &amp; suite</title><summary></summary><content type="html">
  </content><updated>2026-11-26T13:44:02Z</updated>
  <author><name>Nom</name><email></email></author>
</entry>
<entry>
  <id>urn:x:2</id><title></title><summary type="html">&lt;b&gt;Deux&lt;/b&gt;</summary>
  <updated>2026-11-25T13:44:02Z</updated>
</entry>
</feed>"#;

#[test]
fn un_texte_vide_ne_fait_pas_refuser_tout_le_flux() {
    let base = url("https://git.exemple.fr/a/b/-/tags?format=atom");
    let articles = parse_articles(GITLAB.as_bytes(), &base).unwrap();
    assert_eq!(articles.len(), 2);
    assert_eq!(articles[0].title, "V1 & suite");
    assert_eq!((&articles[0].summary, &articles[0].content), (&None, &None));
    assert_eq!(
        articles[0].url.as_deref(),
        Some("https://git.exemple.fr/a/b/-/tags/V1")
    );
    assert_eq!(articles[1].title, "Deux");
    assert_eq!(articles[1].content.as_deref(), Some("<b>Deux</b>"));
    assert_eq!(
        parse_preview(GITLAB.as_bytes(), &base).unwrap().title,
        "projet tags"
    );
    // Coupé au milieu : toujours illisible.
    let cut = &GITLAB.as_bytes()[..GITLAB.len() - 20];
    assert!(parse_articles(cut, &base).is_err());
}

#[test]
fn un_message_sans_titre_prend_le_debut_de_son_texte() {
    let title = |text: &str| {
        let feed = format!(
            "<rss version=\"2.0\"><channel><title>t</title><item><guid>1</guid>\
             <description><![CDATA[{text}]]></description></item></channel></rss>"
        );
        let articles = parse_articles(feed.as_bytes(), &url("https://a.fr/")).unwrap();
        articles[0].title.clone()
    };
    assert_eq!(title("<p>Court</p>"), "Court");
    assert_eq!(title("<img src=x>"), "");
    let long = title(&"déjà vu ".repeat(40));
    assert!(long.ends_with("déjà…") || long.ends_with("vu…"), "{long}");
    assert!(long.chars().count() <= MAX_EXCERPT_CHARS + 1);
    let glued = title(&"é".repeat(400));
    assert_eq!(glued.chars().count(), MAX_EXCERPT_CHARS + 1);
}

// --- Image d'un article, pour les cartes (TAY-73) ---------------------------------

#[test]
fn l_image_d_un_article_vient_du_flux_sinon_du_contenu_et_reste_en_https() {
    let rss = r#"<?xml version="1.0"?>
<rss version="2.0" xmlns:media="http://search.yahoo.com/mrss/">
<channel><title>Blog</title>
<item><title>Vignette</title><link>https://a.fr/1</link><guid>1</guid>
  <media:thumbnail url="https://cdn.a.fr/v1.jpg"/>
  <description><![CDATA[<p><img src="https://cdn.a.fr/autre.jpg"></p>]]></description></item>
<item><title>Pièce jointe</title><link>https://a.fr/2</link><guid>2</guid>
  <enclosure url="https://cdn.a.fr/e2.png" type="image/png" length="10"/></item>
<item><title>Son</title><link>https://a.fr/3</link><guid>3</guid>
  <enclosure url="https://cdn.a.fr/e3.mp3" type="audio/mpeg" length="10"/></item>
<item><title>Contenu</title><link>https://a.fr/billets/4</link><guid>4</guid>
  <description><![CDATA[<p>Texte <img src="http://a.fr/clair.jpg"> <img src="/img/4.webp"></p>]]></description></item>
<item><title>Rien</title><link>https://a.fr/5</link><guid>5</guid>
  <description>Pas d'image.</description></item>
<item><title>Trop long</title><link>https://a.fr/6</link><guid>6</guid>
  <media:thumbnail url="https://cdn.a.fr/"#.to_owned()
        + &"x".repeat(MAX_IMAGE_URL_BYTES)
        + r#".jpg"/></item>
</channel></rss>"#;
    let articles = parse_articles(rss.as_bytes(), &url("https://a.fr/feed")).unwrap();
    let images: Vec<Option<&str>> = articles.iter().map(|a| a.image.as_deref()).collect();
    assert_eq!(
        images,
        [
            Some("https://cdn.a.fr/v1.jpg"),
            Some("https://cdn.a.fr/e2.png"),
            None,
            // L'image en http est écartée ; la relative suit l'adresse de l'article.
            Some("https://a.fr/img/4.webp"),
            None,
            None,
        ]
    );
}

#[test]
fn une_piece_jointe_atom_image_sert_d_image() {
    let atom = r#"<?xml version="1.0"?>
<feed xmlns="http://www.w3.org/2005/Atom"><title>T</title><id>t</id><updated>2026-12-01T00:00:00Z</updated>
<entry><title>A</title><id>a</id><updated>2026-12-01T00:00:00Z</updated>
  <link rel="alternate" href="https://a.fr/a"/>
  <link rel="enclosure" type="image/jpeg" href="https://cdn.a.fr/a.jpg"/></entry>
</feed>"#;
    let articles = parse_articles(atom.as_bytes(), &url("https://a.fr/feed")).unwrap();
    assert_eq!(articles[0].image.as_deref(), Some("https://cdn.a.fr/a.jpg"));
}

// --- Description d'une vidéo (TAY-77) ---------------------------------------------

fn media_feed(entry: &str) -> NewArticle {
    let atom = format!(
        r#"<?xml version="1.0"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:media="http://search.yahoo.com/mrss/">
<title>T</title><id>t</id><updated>2026-12-01T00:00:00Z</updated>
<entry><title>A</title><id>a</id><updated>2026-12-01T00:00:00Z</updated>{entry}</entry></feed>"#
    );
    parse_articles(atom.as_bytes(), &url("https://a.fr/feed"))
        .unwrap()
        .remove(0)
}

#[test]
fn une_video_youtube_a_sa_miniature_et_sa_description() {
    let video = media_feed(
        r#"<link rel="alternate" href="https://www.youtube.com/watch?v=abc"/>
<media:group><media:title>A</media:title>
<media:thumbnail url="https://i4.ytimg.com/vi/abc/hqdefault.jpg"/>
<media:description>Chaîne : https://exemple.fr/a?b=1&amp;c=2.
Jeu &lt;script&gt;alert(1)&lt;/script&gt; javascript:alert(1)

Merci !</media:description></media:group>"#,
    );
    assert_eq!(
        video.content.as_deref(),
        Some(
            "<p><img src=\"https://i4.ytimg.com/vi/abc/hqdefault.jpg\" alt=\"Miniature\"></p>\
             <p>Chaîne : <a href=\"https://exemple.fr/a?b=1&amp;c=2\">https://exemple.fr/a?b=1&amp;c=2</a>.\
             <br>Jeu &lt;script&gt;alert(1)&lt;/script&gt; javascript:alert(1)<br><br>Merci !</p>"
        )
    );
    let summary = video.summary.unwrap();
    assert!(
        summary.starts_with("Chaîne : https://exemple.fr/a?b=1&c=2."),
        "{summary}"
    );
    assert!(summary.ends_with("Merci !"), "{summary}");

    // Sans description, il reste la miniature.
    let mute = media_feed(
        r#"<link rel="alternate" href="https://www.youtube.com/shorts/abc"/>
<media:group><media:thumbnail url="https://i4.ytimg.com/a.jpg"/></media:group>"#,
    );
    assert_eq!(
        mute.content.as_deref(),
        Some("<p><img src=\"https://i4.ytimg.com/a.jpg\" alt=\"Miniature\"></p>")
    );
    assert_eq!(mute.summary, None);
}

#[test]
fn la_description_media_ne_remplace_pas_le_texte_du_flux() {
    let group = r#"<link rel="alternate" href="https://a.fr/1"/><media:group>
<media:thumbnail url="https://a.fr/v.jpg"/><media:description>Média</media:description></media:group>"#;
    let with_text = media_feed(&format!("<summary>Résumé</summary>{group}"));
    assert_eq!(with_text.content.as_deref(), Some("Résumé"));
    let without = media_feed(group);
    assert_eq!(without.content.as_deref(), Some("<p>Média</p>"));
    assert_eq!(without.summary.as_deref(), Some("Média"));
}
