use std::sync::Mutex;

use url::Url;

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
        })
    }
}

#[tokio::test]
async fn une_image_est_rendue_en_adresse_data() {
    let net = FakeImages {
        body: b"\x89PNG\r\n\x1a\n1234".to_vec(),
        calls: Mutex::default(),
    };
    let data = load_image(&net, &Url::parse("https://exemple.fr/a.png").unwrap())
        .await
        .unwrap();
    assert!(data.starts_with("data:image/png;base64,"), "{data}");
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
