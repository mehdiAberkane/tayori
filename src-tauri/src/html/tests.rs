use std::time::{Duration, Instant};

use super::*;

/// Marge large : les tests tournent sans optimisation, sur des machines lentes.
/// Un coût quadratique dépasserait cette limite de très loin.
const SOON: Duration = Duration::from_secs(8);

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
fn dix_megaoctets_hostiles_sont_lus_vite() {
    let size = crate::feeds::MAX_FEED_BYTES;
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
        let raw = format!("<p>{}", unit.repeat(size / unit.len()));
        let start = Instant::now();
        visible_text(&raw, 500);
        assert!(start.elapsed() < SOON, "{unit} : {:?}", start.elapsed());
    }
    let mut attrs = String::from("<a");
    for i in 0..size / 12 {
        attrs.push_str(&format!(" a{i}=''"));
    }
    let start = Instant::now();
    visible_text(&attrs, 500);
    assert!(start.elapsed() < SOON, "attributs : {:?}", start.elapsed());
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
    let start = Instant::now();
    for doc in [parse_document(&raw), parse_fragment(&raw)] {
        assert!(depth(&doc) <= MAX_TREE_DEPTH + CHUNK_BYTES / 3);
        assert!(doc.root_element().text().any(|t| t == "début"));
    }
    assert!(start.elapsed() < SOON, "{:?}", start.elapsed());
}

#[test]
fn une_analyse_trop_longue_est_coupee() {
    let mut raw = String::from("<p>début</p><a");
    for i in 0..300_000 {
        raw.push_str(&format!(" a{i}=''"));
    }
    let start = Instant::now();
    let doc = parse_document(&raw);
    assert!(start.elapsed() < SOON, "{:?}", start.elapsed());
    assert!(doc.root_element().text().any(|t| t == "début"));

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
