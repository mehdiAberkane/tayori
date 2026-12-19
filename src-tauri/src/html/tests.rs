use std::time::{Duration, Instant};

use super::*;

// Les pages hostiles se mesurent par la croissance du temps, pas par une
// durée fixe que la machine, chargée ou non, ne garantit pas (TAY-71) : dix
// fois plus d'octets doivent prendre au plus `MAX_GROWTH` fois plus de temps.
// Un coût linéaire donne environ 10, un coût quadratique environ 100.
const MAX_GROWTH: f64 = 30.0;
/// En dessous, une durée ne se mesure pas bien : elle compte pour cette valeur.
const FLOOR: Duration = Duration::from_millis(2);
/// Passages de chaque mesure : seul le plus rapide compte, un passage ralenti
/// par le reste de la machine n'a pas d'effet.
const RUNS: usize = 3;

fn fastest(read: impl Fn()) -> Duration {
    (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            read();
            start.elapsed()
        })
        .min()
        .unwrap()
        .max(FLOOR)
}

/// Mesures d'un même rapport, au plus : un rapport trop grand est mesuré à
/// nouveau. Un coût quadratique dépasse la limite à chaque fois, un passage
/// ralenti par la machine ne se répète pas.
const ATTEMPTS: usize = 3;

/// Rapport des durées de lecture d'une page de `size` octets et d'une page dix
/// fois plus petite : le plus petit de `ATTEMPTS` mesures, arrêtées dès qu'une
/// passe sous `MAX_GROWTH`.
fn growth(size: usize, make: impl Fn(usize) -> String, read: impl Fn(&str)) -> f64 {
    let (small, big) = (make(size / 10), make(size));
    let mut best = f64::INFINITY;
    for _ in 0..ATTEMPTS {
        let small = fastest(|| read(&small));
        let big = fastest(|| read(&big));
        best = best.min(big.as_secs_f64() / small.as_secs_f64());
        if best < MAX_GROWTH {
            break;
        }
    }
    best
}

fn text(raw: &str) -> String {
    visible_text(raw, 1000)
}

fn depth(html: &Html) -> usize {
    html.tree
        .nodes()
        .map(|n| n.ancestors().count())
        .max()
        .unwrap_or(0)
}

// --- Texte seul ---------------------------------------------------------------

#[test]
fn les_balises_sont_retirees_et_les_entites_decodees() {
    assert_eq!(
        text("<p>Un <em>titre</em> &amp; l&#39;été&hellip;</p>"),
        "Un titre & l'été…"
    );
    assert_eq!(text("<b>Mo</b>yen"), "Moyen");
    assert_eq!(
        text("a<!-- <b>non</b> > -->b<!-->c<!--->d<!doctype x>e<?php f ?>g</>h"),
        "abcdegh"
    );
    assert_eq!(
        text("<a title='x > y' href=\"z>\" data-n=1>lien</a>"),
        "lien"
    );
    assert_eq!(text("<a title = '>' b>lien</a\n>"), "lien");
    assert_eq!(
        text("<p>Un.</p><P>Deux<br/>trois</P><ul><li>a</li><li>b</li></ul>"),
        "Un. Deux trois a b"
    );
    // Sans balise, le texte est déjà du texte : rien n'est décodé.
    assert_eq!(text(" a &amp; \n b "), "a &amp; b");
}

#[test]
fn un_signe_inferieur_isole_est_du_texte() {
    assert_eq!(text("1 < 2 et 3 <4 <b>ok</b>"), "1 < 2 et 3 <4 ok");
    // Les morceaux recollés ne reforment pas une balise.
    assert_eq!(text("<<b></b>script>alert(1)"), "<script>alert(1)");
    assert_eq!(text("<i>&lt;b&gt;</i>"), "<b>");
}

#[test]
fn les_scripts_styles_et_modeles_sont_ecartes() {
    assert_eq!(
        text("A<script>if (a</b) '<p>'</script >B<STYLE>p{}</Style>C<noscript>n</noscript>D"),
        "ABCD"
    );
    assert_eq!(
        text("A<template>x<template>y</template>z</template>B"),
        "AB"
    );
    assert_eq!(text("A<script>sans fin <b>x</b>"), "A");
    assert_eq!(text("A<script>x</scripts>y</script>B"), "AB");
    assert_eq!(text("<title>T &amp; <b></title>U"), "T & <b>U");
}

#[test]
fn un_html_coupe_ne_panique_pas() {
    for raw in [
        "<",
        "a<",
        "</",
        "<a",
        "<a b",
        "<a b=",
        "<a b='",
        "<!",
        "<!-",
        "<!--",
        "<é>é",
        "<script",
        "<a é='é",
    ] {
        text(raw);
    }
    assert_eq!(text("<é>é"), "<é>é");
}

#[test]
fn la_longueur_est_bornee() {
    assert_eq!(visible_text("<p>été été", 5), "été é");
    assert_eq!(visible_text("<p>été été", 4), "été");
    assert_eq!(visible_text("abc", 0), "");
    assert_eq!(
        visible_text(&"&hellip;".repeat(50).replace("&", "<i>&"), 40),
        "…".repeat(40)
    );
}

#[test]
fn le_temps_de_lecture_d_une_page_hostile_croit_comme_sa_taille() {
    // Le quart d'un flux maximal : assez pour voir la croissance, et le test
    // reste court sans optimisation.
    let size = crate::feeds::MAX_FEED_BYTES / 4;
    let read = |raw: &str| {
        visible_text(raw, 500);
    };
    for unit in [
        "<div>",
        "<b>",
        "<template>",
        "<",
        "</",
        "<a b='>",
        "<!--",
        "</script",
        "&",
        "<title>",
        "<ul><li>",
        " ",
    ] {
        let page = |n: usize| format!("<p>{}", unit.repeat(n / unit.len()));
        let growth = growth(size, page, read);
        assert!(growth < MAX_GROWTH, "{unit} : ×{growth:.1}");
    }
    let attrs = |n: usize| {
        let mut attrs = String::from("<a");
        for i in 0..n / 12 {
            attrs.push_str(&format!(" a{i}=''"));
        }
        attrs
    };
    let growth = growth(size, attrs, read);
    assert!(growth < MAX_GROWTH, "attributs : ×{growth:.1}");
}

/// La mesure voit bien un coût quadratique : sinon le test précédent ne
/// prouverait rien.
#[test]
fn la_mesure_de_croissance_voit_un_cout_quadratique() {
    let quadratic = |raw: &str| {
        let bytes = raw.as_bytes();
        let mut sum = 0u64;
        for i in 0..bytes.len() {
            for b in &bytes[i..] {
                sum = sum.wrapping_add(u64::from(*b));
            }
        }
        std::hint::black_box(sum);
    };
    let page = |n: usize| "<div>".repeat(n / 5);
    let growth = growth(10_000, page, quadratic);
    assert!(growth > MAX_GROWTH, "×{growth:.1}");
}

// --- Arbre --------------------------------------------------------------------

#[test]
fn un_arbre_normal_est_complet() {
    let page = format!(
        "<html><body>{}<p id=fin>é</p></body></html>",
        "<div><p>été</p></div>".repeat(2000)
    );
    assert_eq!(
        parse_document(&page).html(),
        Html::parse_document(&page).html()
    );
    assert_eq!(
        parse_fragment(&page).html(),
        Html::parse_fragment(&page).html()
    );
    assert_eq!(parse_fragment("").html(), Html::parse_fragment("").html());
}

#[test]
fn un_arbre_trop_profond_est_coupe() {
    let raw = format!(
        "<p>début</p>{}",
        "<div>".repeat(crate::feeds::MAX_PAGE_BYTES / 5)
    );
    // La lecture s'arrête au premier morceau trop profond : le reste de la page
    // n'est pas lu, c'est ce qui borne la durée.
    for doc in [parse_document(&raw), parse_fragment(&raw)] {
        assert!(depth(&doc) <= MAX_TREE_DEPTH + CHUNK_BYTES / 3);
        assert!(doc.root_element().text().any(|t| t == "début"));
        let divs = doc.tree.nodes().filter(|n| n.value().is_element()).count();
        assert!(divs < MAX_TREE_DEPTH + CHUNK_BYTES, "{divs} éléments lus");
    }
}

#[test]
fn une_analyse_trop_longue_est_coupee() {
    let mut raw = String::from("<p>début</p><a");
    for i in 0..300_000 {
        raw.push_str(&format!(" a{i}=''"));
    }
    // Avec une durée accordée courte, la balise n'est lue qu'en partie : sans
    // limite, ses attributs occuperaient l'analyseur pendant des heures.
    let sink = HtmlTreeSink::new(Html::new_document());
    let doc = feed(
        driver::parse_document(sink, Default::default()),
        &raw,
        Duration::from_millis(100),
    );
    assert!(doc.root_element().text().any(|t| t == "début"));
    let a = doc.select(&scraper::Selector::parse("a").unwrap()).next();
    let read = a.map_or(0, |a| a.value().attrs().count());
    assert!(read < 300_000, "{read} attributs lus");

    // Sans temps accordé, seul le premier morceau est lu.
    let sink = HtmlTreeSink::new(Html::new_document());
    let page = "<p>x</p>".repeat(10_000);
    let doc = feed(
        driver::parse_document(sink, Default::default()),
        &page,
        Duration::ZERO,
    );
    assert_eq!(
        doc.root_element().text().count(),
        CHUNK_BYTES / "<p>x</p>".len()
    );
}

#[test]
fn le_texte_d_un_element_ne_sort_pas_de_lui() {
    let doc = parse_document(
        "<div id=a>1<b>2<script>non</script></b><p>3</p></div><div id=b>4</div><template><i>5</i></template>",
    );
    let pick = |css: &str| {
        let sel = scraper::Selector::parse(css).unwrap();
        doc.select(&sel).next()
    };
    assert_eq!(element_text(pick("#a").unwrap(), 100), "123");
    assert_eq!(element_text(pick("#b").unwrap(), 100), "4");
    assert_eq!(element_text(pick("body").unwrap(), 2), "12");
    assert_eq!(element_text(pick("script").unwrap(), 100), "");
}
