use super::*;
use crate::reader::sanitize;

const PARAGRAPH: &str = "Un paragraphe assez long pour compter comme du texte suivi, \
     avec une <a href='/lien'>référence</a> et de <strong>l'emphase</strong> au milieu de la phrase.";

fn url() -> Url {
    Url::parse("https://exemple.fr/2026/billet").unwrap()
}

fn paragraphs(n: usize) -> String {
    format!("<p>{PARAGRAPH}</p>").repeat(n)
}

fn run(html: &str) -> Result<String, FullTextError> {
    extract(
        html.as_bytes(),
        None,
        &url(),
        "Mon billet",
        "<p>Extrait…</p>",
    )
}

#[test]
fn l_article_est_trouve_sans_ce_qui_l_entoure() {
    let html = format!(
        "<html><head><title>T</title><script>x()</script></head><body class='sidebar'>
         <nav>Menu du site</nav><header><h1>Nom du site</h1></header>
         <main><article class='post'><h1>Mon  Billet</h1><h2>Intertitre</h2>{}
           <div class='share-buttons'>Partagez ce billet avec tous vos amis et collègues dès maintenant</div>
           <picture><source srcset='x'><img src='/a.png' alt='Schéma'></picture>
           <img src='data:image/gif;base64,x' data-src='/b.png' alt=''>
           <aside>Encart publicitaire</aside></article>
         <section id='comments'>{}</section></main>
         <div hidden>Caché</div><footer>Mentions légales</footer></body></html>",
        paragraphs(4),
        paragraphs(9)
    );
    let found = run(&html).unwrap();
    assert!(found.contains("<h2>Intertitre</h2>"));
    assert!(found.contains(r#"<a href="https://exemple.fr/lien">référence</a>"#));
    assert!(found.contains(r#"<img src="https://exemple.fr/a.png" alt="Schéma">"#));
    assert!(found.contains("https://exemple.fr/b.png"));
    assert_eq!(found.matches("<p>").count(), 4);
    for absent in [
        "Menu",
        "Mon  Billet",
        "Partagez",
        "Encart",
        "Caché",
        "Mentions",
        "x()",
    ] {
        assert!(!found.contains(absent), "{absent} : {found}");
    }
    // Ce qui est rangé se relit à l'identique par le lecteur.
    let again = sanitize(&found, Some(&url()));
    assert_eq!(to_html(&again), found);
    assert_eq!(again.images.len(), 2);
}

#[test]
fn sans_balise_article_le_bloc_de_texte_est_retenu() {
    let teasers = "<article><p>Un autre billet, dont voici le début sur une ligne.</p></article>";
    let html = format!(
        "<body><div class=haut>Bienvenue</div><div class=page><div class=texte>{}</div>
         <div class=suite>{teasers}</div></div></body>",
        paragraphs(5)
    );
    let found = run(&html).unwrap();
    assert_eq!(found.matches("<p>").count(), 5);
    assert!(!found.contains("Bienvenue") && !found.contains("autre billet"));

    // Le texte désigné par la page, même sans paragraphes.
    let line = "Une ligne de texte sans paragraphe, séparée par des retours.<br>".repeat(6);
    let html = format!("<div>Date</div><div itemprop='articleBody'>{line}</div>");
    let found = run(&html).unwrap();
    assert!(found.starts_with("Une ligne") && !found.contains("Date"));
}

#[test]
fn rien_de_dangereux_n_est_range() {
    let html = format!(
        "<article>{}<p onclick='x()' style='a'>&lt;script&gt;alert(1)&lt;/script&gt;</p>
         <a href='javascript:x()'>piège</a><a href='/a?b=1&amp;c=%22'>ok \"</a>
         <iframe src='https://x.fr'></iframe><svg onload='x()'></svg></article>",
        paragraphs(3)
    );
    let found = run(&html).unwrap();
    assert!(found.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    for absent in [
        "<script",
        "onclick",
        "style=",
        "javascript:",
        "iframe",
        "svg",
        "onload",
    ] {
        assert!(!found.contains(absent), "{absent} : {found}");
    }
    assert!(found.contains(r#"href="https://exemple.fr/a?b=1&amp;c=%22""#));
}

#[test]
fn une_page_sans_article_ou_sans_rien_de_plus_est_refusee() {
    for html in [
        "",
        "<div id=root></div><script>app()</script>",
        "<p>Abonnez-vous.</p>",
    ] {
        assert_eq!(run(html), Err(FullTextError::NotFound), "{html}");
    }
    let body = paragraphs(4);
    assert_eq!(
        extract(body.as_bytes(), None, &url(), "", &body),
        Err(FullTextError::NothingMore)
    );
}

#[test]
fn la_taille_rangee_est_bornee() {
    let huge = format!("<article>{}</article>", paragraphs(8000));
    let found = run(&huge).unwrap();
    assert!(found.len() > MAX_CONTENT_BYTES / 2 && found.len() <= MAX_CONTENT_BYTES);
    // Imbrication folle : borné aussi, sans débordement de pile.
    let deep = format!("{}{}", "<div>".repeat(100_000), paragraphs(5));
    let _ = run(&deep);
}

#[test]
fn l_encodage_annonce_est_suivi() {
    let latin = |meta: &str| {
        let text = format!("<head>{meta}</head><article>{}</article>", paragraphs(3));
        encoding_rs::WINDOWS_1252.encode(&text).0.into_owned()
    };
    let read = |body: Vec<u8>, kind: Option<&str>| {
        extract(&body, kind, &url(), "", "")
            .unwrap()
            .contains("référence")
    };
    assert!(read(latin(""), Some("text/html; charset=ISO-8859-1")));
    assert!(read(
        latin("<meta charset='iso-8859-1'>"),
        Some("text/html")
    ));
    assert!(!read(latin(""), None));
    assert_eq!(charset_in("charset=inconnu"), None);
}
