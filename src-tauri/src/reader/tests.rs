use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use url::Url;

use super::images::{ArticleImages, MAX_PARALLEL, MAX_TOTAL_BYTES};
use super::*;
use crate::net::Fetched;

fn base() -> Url {
    Url::parse("https://exemple.fr/blog/billet").unwrap()
}

fn clean(html: &str) -> Sanitized {
    sanitize(html, Some(&base()))
}

/// Toutes les balises de l'arbre, pour vérifier ce qui passe.
fn tags(nodes: &[Node]) -> Vec<String> {
    let mut out = Vec::new();
    for n in nodes {
        match n {
            Node::Text { .. } => {}
            Node::Element { tag, children } => {
                out.push((*tag).to_owned());
                out.extend(tags(children));
            }
            Node::Link { children, .. } => {
                out.push("a".to_owned());
                out.extend(tags(children));
            }
            Node::Image { .. } => out.push("img".to_owned()),
        }
    }
    out
}

fn text(nodes: &[Node]) -> String {
    nodes
        .iter()
        .map(|n| match n {
            Node::Text { text } => text.clone(),
            Node::Element { children, .. } | Node::Link { children, .. } => text(children),
            Node::Image { alt, .. } => format!("<img:{alt}>"),
        })
        .collect()
}

/// L'arbre sérialisé, tel que la fenêtre le reçoit.
fn json(s: &Sanitized) -> String {
    serde_json::to_string(&s.nodes).unwrap()
}

const ALLOWED: &[&str] = &[
    "p",
    "br",
    "hr",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ul",
    "ol",
    "li",
    "dl",
    "dt",
    "dd",
    "blockquote",
    "pre",
    "code",
    "em",
    "strong",
    "u",
    "s",
    "sub",
    "sup",
    "small",
    "mark",
    "figure",
    "figcaption",
    "table",
    "thead",
    "tbody",
    "tfoot",
    "tr",
    "th",
    "td",
    "caption",
    "div",
    "a",
    "img",
];

fn assert_inert(s: &Sanitized) {
    for tag in tags(&s.nodes) {
        assert!(ALLOWED.contains(&tag.as_str()), "balise inattendue : {tag}");
    }
    let j = json(s).to_lowercase();
    for mot in [
        "javascript:",
        "onerror",
        "onload",
        "onclick",
        "style=",
        "data:",
        "vbscript:",
    ] {
        assert!(!j.contains(mot), "« {mot} » est passé : {j}");
    }
    for url in s.links.iter().chain(&s.images) {
        assert!(matches!(url.scheme(), "http" | "https"), "{url}");
    }
    for url in &s.images {
        assert_eq!(url.scheme(), "https");
    }
}

#[test]
fn les_scripts_disparaissent_avec_leur_contenu() {
    let s = clean(
        "<p>Avant<script>alert('x')</script>après</p>\
         <SCRIPT type=module>import('x')</SCRIPT><noscript>caché</noscript>",
    );
    assert_inert(&s);
    assert_eq!(text(&s.nodes), "Avantaprès");
}

#[test]
fn les_attributs_d_evenement_et_les_styles_ne_passent_pas() {
    let s = clean(
        r#"<p onclick="alert(1)" style="position:fixed" class="x" id="y">texte</p>
           <img src="https://exemple.fr/a.png" onerror="alert(1)" onload="alert(2)" alt="A">
           <style>body{display:none}</style><div style="background:url(javascript:alert(1))">ok</div>"#,
    );
    assert_inert(&s);
    assert_eq!(
        text(&s.nodes).split_whitespace().collect::<Vec<_>>(),
        ["texte", "<img:A>", "ok"]
    );
}

#[test]
fn les_liens_javascript_data_et_autres_deviennent_du_texte() {
    let s = clean(
        r#"<a href="javascript:alert(1)">un</a>
           <a href="  JaVaScRiPt:alert(1)">deux</a>
           <a href="jav&#x09;ascript:alert(1)">trois</a>
           <a href="data:text/html,<script>alert(1)</script>">quatre</a>
           <a href="vbscript:x">cinq</a>
           <a href="mailto:a@exemple.fr">six</a>
           <a href="file:///etc/passwd">sept</a>
           <a href="https://moi:secret@exemple.fr/">huit</a>"#,
    );
    assert_inert(&s);
    assert!(s.links.is_empty(), "{:?}", s.links);
    let t = text(&s.nodes);
    for mot in [
        "un", "deux", "trois", "quatre", "cinq", "six", "sept", "huit",
    ] {
        assert!(t.contains(mot), "le texte du lien reste : {mot}");
    }
}

#[test]
fn cadres_formulaires_objets_et_svg_disparaissent() {
    let s = clean(
        r#"<iframe src="https://evil.fr"></iframe><frameset><frame src="x"></frameset>
           <form action="https://evil.fr"><input name="mdp"><button>Envoyer</button></form>
           <object data="x.swf"></object><embed src="x">
           <svg><script>alert(1)</script><a xlink:href="javascript:alert(1)">s</a></svg>
           <math><mi xlink:href="javascript:alert(1)">m</mi></math>
           <video src="https://exemple.fr/v.mp4"></video><template><p>t</p></template>
           <meta http-equiv="refresh" content="0;url=https://evil.fr"><base href="https://evil.fr/">
           <p>reste</p>"#,
    );
    assert_inert(&s);
    assert_eq!(text(&s.nodes).trim(), "reste");
}

#[test]
fn les_pieges_d_analyse_ne_passent_pas() {
    let s = clean(
        "<scr<script>ipt>alert(1)</script><p>a</p>\
         <!-- <script>alert(1)</script> -->\
         <![CDATA[<script>alert(1)</script>]]>\
         <img src=x:alert(1) onerror=alert(1)>\
         <a href=\"https://exemple.fr/\" onmouseover=\"alert(1)\">b</a>\
         <p><b><i><u>imbriqué",
    );
    assert_inert(&s);
    assert_eq!(s.links.len(), 1);
    assert!(text(&s.nodes).contains("imbriqué"));
}

#[test]
fn une_image_http_ou_data_n_est_pas_chargee_mais_son_texte_reste() {
    let s = clean(
        r#"<img src="http://exemple.fr/a.png" alt="en clair">
           <img src="data:image/png;base64,AAAA" alt="inline">
           <img src="https://exemple.fr/b.png">"#,
    );
    assert_inert(&s);
    assert_eq!(s.images.len(), 1);
    assert_eq!(s.images[0].as_str(), "https://exemple.fr/b.png");
    let t = text(&s.nodes);
    assert!(t.contains("[en clair]") && t.contains("[inline]"));
}

#[test]
fn un_article_avec_images_et_code_garde_sa_structure() {
    let s = clean(
        r#"<h2>Titre</h2>
           <p>Voir <a href="/doc">la doc</a> et <code>cargo test</code>.</p>
           <figure><img src="images/schema.png" alt="Schéma"><figcaption>Légende</figcaption></figure>
           <pre><code>fn main() {
    println!("&lt;b&gt;");
}</code></pre>
           <ul><li>un</li><li>deux</li></ul>
           <blockquote>citation</blockquote>"#,
    );
    assert_inert(&s);
    assert_eq!(s.links[0].as_str(), "https://exemple.fr/doc");
    assert_eq!(
        s.images[0].as_str(),
        "https://exemple.fr/blog/images/schema.png"
    );
    let t = tags(&s.nodes);
    for tag in [
        "h2",
        "p",
        "a",
        "code",
        "figure",
        "img",
        "figcaption",
        "pre",
        "ul",
        "li",
        "blockquote",
    ] {
        assert!(t.contains(&tag.to_owned()), "{tag} manquant : {t:?}");
    }
    // Le code garde ses retours à la ligne et ses chevrons, en texte.
    assert!(text(&s.nodes).contains("fn main() {\n    println!(\"<b>\");\n}"));
}

#[test]
fn liens_et_images_sont_numerotes_dans_l_ordre() {
    let s = clean(
        r#"<a href="https://a.fr/">a</a><img src="https://i.fr/1.png"><a href="https://b.fr/">b</a>"#,
    );
    assert!(matches!(&s.nodes[0], Node::Link { index: 0, href, .. } if href == "https://a.fr/"));
    assert!(matches!(&s.nodes[1], Node::Image { index: 0, .. }));
    assert!(matches!(&s.nodes[2], Node::Link { index: 1, .. }));
    assert_eq!(s.links.len(), 2);
}

#[test]
fn un_contenu_demesure_est_borne() {
    let profond = "<div>".repeat(500) + "fond" + &"</div>".repeat(500);
    let s = clean(&profond);
    assert!(!text(&s.nodes).contains("fond"), "profondeur bornée");
    let large = "<p>x</p>".repeat(50_000);
    let s = clean(&large);
    assert!(tags(&s.nodes).len() <= 20_000);
}

#[test]
fn le_type_d_image_est_reconnu_a_ses_octets() {
    assert_eq!(sniff_image(b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
    assert_eq!(sniff_image(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
    assert_eq!(sniff_image(b"GIF89a..."), Some("image/gif"));
    assert_eq!(sniff_image(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
    assert_eq!(sniff_image(b"<svg onload=alert(1)>"), None);
    assert_eq!(sniff_image(b"<html>"), None);
    assert_eq!(sniff_image(b""), None);
}

/// Faux réseau qui rend toujours le même corps et note les adresses demandées.
struct FakeImages {
    body: Vec<u8>,
    calls: Mutex<Vec<String>>,
}

impl Fetch for FakeImages {
    async fn fetch(&self, url: &Url, _max: usize) -> Result<Fetched, NetError> {
        self.calls.lock().unwrap().push(url.to_string());
        Ok(Fetched {
            url: url.clone(),
            content_type: Some("image/png".into()),
            body: self.body.clone(),
            validators: Default::default(),
            moved_to: None,
        })
    }
}

/// Une image chargée seule, comme par `ArticleImages`.
async fn load_image(net: &FakeImages, url: &Url) -> Result<Vec<u8>, ImageError> {
    pack_image(fetch_image(net, url).await?)
}

/// L'image part en binaire, précédée de son type : plus de base64 (TAY-59).
#[tokio::test]
async fn une_image_part_en_binaire_precedee_de_son_type() {
    let png = b"\x89PNG\r\n\x1a\n1234".to_vec();
    let net = FakeImages {
        body: png.clone(),
        calls: Mutex::default(),
    };
    let packed = load_image(&net, &Url::parse("https://exemple.fr/a.png").unwrap())
        .await
        .unwrap();
    let mime = b"image/png";
    assert_eq!(usize::from(packed[0]), mime.len());
    assert_eq!(&packed[1..=mime.len()], mime);
    assert_eq!(&packed[1 + mime.len()..], png.as_slice());
}

#[tokio::test]
async fn une_image_non_https_interne_ou_deguisee_est_refusee() {
    let svg = FakeImages {
        body: b"<svg onload=alert(1)>".to_vec(),
        calls: Mutex::default(),
    };
    assert_eq!(
        load_image(&svg, &Url::parse("https://exemple.fr/a.png").unwrap()).await,
        Err(ImageError::NotAnImage),
        "le type annoncé ne suffit pas"
    );
    assert_eq!(
        load_image(&svg, &Url::parse("http://exemple.fr/a.png").unwrap()).await,
        Err(ImageError::NotHttps)
    );
    assert!(matches!(
        load_image(&svg, &Url::parse("https://192.168.1.1/a.png").unwrap()).await,
        Err(ImageError::Net(NetError::BlockedAddress(_)))
    ));
    assert_eq!(
        svg.calls.lock().unwrap().len(),
        1,
        "pas de requête pour les refus"
    );
}

// --- Images bornées ------------------------------------------------------------

/// Faux réseau lent : compte les requêtes et le plus grand nombre à la fois.
#[derive(Default)]
struct SlowImages {
    body: Vec<u8>,
    too_large: bool,
    calls: AtomicUsize,
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
}

impl SlowImages {
    fn with(size: usize) -> Self {
        let mut body = b"\x89PNG\r\n\x1a\n".to_vec();
        body.resize(size, 0);
        Self {
            body,
            ..Self::default()
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl Fetch for SlowImages {
    async fn fetch(&self, url: &Url, max_bytes: usize) -> Result<Fetched, NetError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_in_flight.fetch_max(now, Ordering::SeqCst);
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        if self.too_large {
            return Err(NetError::TooLarge { max_bytes });
        }
        Ok(Fetched {
            url: url.clone(),
            content_type: None,
            body: self.body.clone(),
            validators: Default::default(),
            moved_to: None,
        })
    }
}

#[tokio::test]
async fn un_article_de_vingt_mille_images_ne_lance_que_des_requetes_bornees() {
    let html: String = (0..20_000)
        .map(|i| format!("<img src='https://exemple.fr/{i}.png' alt='n{i}'>"))
        .collect();
    let s = sanitize(&html, None);
    assert_eq!(s.images.len(), MAX_IMAGES);
    // Les images en trop laissent leur texte alternatif.
    assert_eq!(
        s.nodes[MAX_IMAGES],
        Node::Text {
            text: "[n50]".to_owned()
        }
    );

    let images = ArticleImages::default();
    images.open(1, s.images);
    let net = SlowImages::with(100);
    // La fenêtre demanderait tout, y compris des numéros qui n'existent pas.
    let results =
        futures_util::future::join_all((0..20_000).map(|i| images.load(&net, 1, i))).await;
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), MAX_IMAGES);
    assert_eq!(net.calls(), MAX_IMAGES);
    assert!(net.max_in_flight.load(Ordering::SeqCst) <= MAX_PARALLEL);
}

#[tokio::test]
async fn le_total_charge_par_article_est_borne() {
    let urls: Vec<Url> = (0..MAX_IMAGES)
        .map(|i| Url::parse(&format!("https://exemple.fr/{i}.png")).unwrap())
        .collect();
    // Des images trop lourdes sont refusées, mais ont coûté.
    let refused = SlowImages {
        too_large: true,
        ..SlowImages::default()
    };
    for net in [SlowImages::with(MAX_IMAGE_BYTES), refused] {
        let images = ArticleImages::default();
        images.open(1, urls.clone());
        let results =
            futures_util::future::join_all((0..MAX_IMAGES).map(|i| images.load(&net, 1, i))).await;
        assert!(net.calls() < MAX_TOTAL_BYTES / MAX_IMAGE_BYTES + MAX_PARALLEL);
        assert_eq!(results.last(), Some(&Err(ImageError::BudgetSpent)));
        // Rouvrir l'article redonne un budget.
        images.open(1, urls.clone());
        assert_ne!(images.load(&net, 1, 0).await, Err(ImageError::BudgetSpent));
    }
}

#[tokio::test]
async fn les_images_en_attente_d_un_article_quitte_ne_sont_pas_demandees() {
    let url = Url::parse("https://exemple.fr/a.png").unwrap();
    let images = ArticleImages::default();
    let net = SlowImages::with(100);
    assert_eq!(images.load(&net, 1, 0).await, Err(ImageError::NotOpen));

    images.open(1, vec![url.clone(); MAX_IMAGES]);
    let loads = futures_util::future::join_all((0..MAX_IMAGES).map(|i| images.load(&net, 1, i)));
    // Avancé juste après le départ des premières requêtes, avant leur réponse.
    let leave = async { images.open(2, vec![url]) };
    let (results, ()) = tokio::join!(loads, leave);
    assert_eq!(net.calls(), MAX_PARALLEL);
    assert_eq!(results.last(), Some(&Err(ImageError::NotOpen)));
    assert!(images.load(&net, 2, 0).await.is_ok());
}

/// Vignette d'une carte (TAY-73) : https seulement, format reconnu.
#[tokio::test]
async fn une_vignette_est_verifiee_comme_une_image_du_lecteur() {
    let png = b"\x89PNG\r\n\x1a\n1234".to_vec();
    let net = FakeImages {
        body: png.clone(),
        calls: Mutex::default(),
    };
    let packed = load_thumbnail(&net, &Url::parse("https://exemple.fr/v.png").unwrap())
        .await
        .unwrap();
    assert!(packed.ends_with(&png));
    assert_eq!(
        load_thumbnail(&net, &Url::parse("http://exemple.fr/v.png").unwrap()).await,
        Err(ImageError::NotHttps)
    );
    assert!(matches!(
        load_thumbnail(&net, &Url::parse("https://127.0.0.1/v.png").unwrap()).await,
        Err(ImageError::Net(_))
    ));
    let svg = FakeImages {
        body: b"<svg onload=alert(1)>".to_vec(),
        calls: Mutex::default(),
    };
    assert_eq!(
        load_thumbnail(&svg, &Url::parse("https://exemple.fr/v.svg").unwrap()).await,
        Err(ImageError::NotAnImage)
    );
    assert_eq!(
        net.calls.lock().unwrap().len(),
        1,
        "rien demandé pour les refus"
    );
}
