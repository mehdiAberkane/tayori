use url::Url;

use super::*;
use crate::reader::sanitize;

/// 17 décembre 2026, 23 h 30 UTC.
const NOW: i64 = 1_797_550_200;

fn md(html: &str) -> String {
    let base = Url::parse("https://exemple.fr/a/").unwrap();
    render(&sanitize(html, Some(&base)))
}

#[test]
fn la_mise_en_forme_du_contenu_est_gardee() {
    assert_eq!(
        md(
            "<h2>Un  titre</h2><p>Du <b>gras</b>, de l'<i>italique</i>\n et <code>du code</code>.</p>"
        ),
        "### Un titre\n\nDu **gras**, de l'*italique* et `du code`."
    );
    assert_eq!(
        md(r#"<p>Voir <a href="/x?a=1&amp;b=(2)">la <b>page</b></a>.</p>"#),
        "Voir [la **page**](<https://exemple.fr/x?a=1&b=(2)>)."
    );
    assert_eq!(
        md("<blockquote><p>a</p><p>b</p></blockquote><hr>"),
        "> a\n>\n> b\n\n---"
    );
    assert_eq!(md("<p>un<br>deux<br></p>"), "un\\\ndeux");
    assert_eq!(md("<p><b> gras </b>suite</p>"), "**gras** suite");
    assert_eq!(md("<b><p>a</p><p>b</p></b>"), "a\n\nb");
}

#[test]
fn les_listes_s_imbriquent() {
    assert_eq!(
        md("<ol><li>un<ul><li>a</li><li>b</li></ul></li><li><p>deux</p><p>suite</p></li></ol>"),
        "1. un\n\n   - a\n   - b\n2. deux\n\n   suite"
    );
    assert_eq!(md("<ul> <li> </li> </ul>"), "");
}

#[test]
fn un_tableau_garde_ses_cases() {
    assert_eq!(
        md(
            "<table><caption>Prix</caption><tr><th>A</th><th>B|C</th></tr><tr><td>1<br>2</td></tr></table>"
        ),
        "Prix\n\n| A | B\\|C |\n| --- | --- |\n| 1 2 |  |"
    );
}

#[test]
fn le_code_ne_peut_pas_sortir_de_sa_cloture() {
    assert_eq!(
        md("<pre><code>a\n```\n&lt;script&gt;\n  b</code></pre>"),
        "````\na\n```\n<script>\n  b\n````"
    );
    assert_eq!(
        md("<p><code>a`b</code> <code>`</code></p>"),
        "``a`b`` `` ` ``"
    );
}

#[test]
fn le_texte_d_un_flux_reste_du_texte() {
    assert_eq!(
        escape("<script>alert(1)</script> &lt; ![x](http://a) [[b]] **c** `d`"),
        r"\<script\>alert(1)\</script\> \&lt; !\[x\](http://a) \[\[b\]\] \*\*c\*\* \`d\`"
    );
    assert_eq!(escape("  un\n\n# deux\u{202E}\u{0} "), "un # deux");
    for (html, expected) in [
        ("<p># a</p>", "\\# a"),
        ("<p>- a</p>", "\\- a"),
        ("<p>--- </p>", "\\---"),
        ("<p>12. a</p>", "12\\. a"),
        ("<p>1) a</p>", "1\\) a"),
        ("<p>a<br>+ b</p>", "a\\\n\\+ b"),
        ("<p>a<br>===</p>", "a\\\n\\==="),
        ("<p>12 mai</p>", "12 mai"),
        // Un « \ » de fin ne doit pas échapper ce qui suit.
        ("<p>C:\\<br></p>", "C:\\\\"),
        ("<p><b>x\\</b></p>", "**x\\\\**"),
    ] {
        assert_eq!(md(html), expected, "{html}");
    }
}

#[test]
fn une_image_devient_un_lien_et_ne_se_charge_pas() {
    let text = md(r#"<p><img src="/i.png" alt="Un ]( chat"><img src="/j.png"></p>"#);
    assert_eq!(
        text,
        "[Image : Un \\]( chat](<https://exemple.fr/i.png>)[Image](<https://exemple.fr/j.png>)"
    );
    assert!(!text.contains("!["));
    assert_eq!(
        md(r#"<a href="https://b.fr/"><img src="/i.png" alt="chat"></a>"#),
        "[chat](<https://b.fr/>)"
    );
}

#[test]
fn une_adresse_ne_peut_pas_se_refermer() {
    let text = md(r#"<a href="https://b.fr/?q=a>)\<b#>x">lien</a>"#);
    let inside = text
        .strip_prefix("[lien](<")
        .and_then(|t| t.strip_suffix(">)"))
        .unwrap();
    assert!(!inside.contains(['<', '>', '\\', ' ']), "{inside}");
    // Un lien refusé laisse son texte.
    assert_eq!(md(r#"<a href="javascript:alert(1)">x</a>"#), "x");
    assert_eq!(article_link(Some("javascript:alert(1)")), None);
    assert_eq!(article_link(Some("https://u:p@b.fr/")), None);
}

#[test]
fn la_date_suit_le_decalage_de_la_fenetre() {
    assert_eq!(Clock::new(NOW, 0).today(), "2026-12-17");
    assert_eq!(Clock::new(NOW, 60).today(), "2026-12-18");
    assert_eq!(Clock::new(NOW, -24 * 60).today(), "2026-12-17");
    assert_eq!(Clock::new(i64::MAX, i32::MAX).today(), "");
}

#[test]
fn le_nom_de_fichier_propose_est_sans_danger() {
    assert_eq!(
        file_stem("L'Été à Tōkyō : 10 idées !"),
        "tayori-l-ete-a-tokyo-10-idees"
    );
    assert_eq!(file_stem("../../etc/passwd"), "tayori-etc-passwd");
    assert_eq!(file_stem("CON"), "tayori-con");
    assert_eq!(file_stem("日本"), "tayori");
    assert!(file_stem(&"mot ".repeat(100)).len() <= 60);
}

#[test]
fn l_export_dit_ou_en_est_un_avis_qui_touche_mes_produits() {
    use crate::db::{Article, Triage};
    let mut article = Article {
        id: 1,
        source_id: 1,
        guid: None,
        url: None,
        title: "Faille dans OpenSSL".into(),
        summary: None,
        author: None,
        published_at: None,
        received_at: NOW,
        is_read: false,
        is_kept: false,
        sort_at: NOW,
        severity: None,
        cvss: Some(7.5),
        epss: None,
        exploited: false,
        products: vec!["OpenSSL".into()],
        group_id: None,
        sources: 1,
        url_key: None,
        watched: Vec::new(),
        muted_by: None,
        triage: None,
        has_image: false,
    };
    let empty = sanitize("", None);
    let clock = Clock::new(NOW, 0);
    let line = |a: &Article| {
        article_markdown(a, None, &empty, &[], clock)
            .lines()
            .find(|l| l.starts_with("**"))
            .unwrap()
            .to_owned()
    };
    assert_eq!(
        line(&article),
        "**CVSS 7,5 · Produits : OpenSSL · À traiter**"
    );
    article.triage = Some(Triage::Fixed);
    assert!(line(&article).ends_with("· Corrigé**"));
    article.triage = Some(Triage::NotAffected);
    assert!(line(&article).ends_with("· Non concerné**"));
    // Hors de mes produits, aucun suivi.
    article.products.clear();
    assert_eq!(line(&article), "**CVSS 7,5**");
}

#[test]
fn les_surlignages_s_exportent_echappes_et_groupes_par_article() {
    use crate::db::{Highlight, HighlightEntry};
    let h = |id: i64, article_id: i64, quote: &str, note: &str| Highlight {
        id,
        article_id,
        quote: quote.into(),
        note: note.into(),
        created_at: NOW,
    };
    let entry = |highlight: Highlight, title: &str, url: Option<&str>| HighlightEntry {
        highlight,
        article_title: title.into(),
        article_url: url.map(str::to_owned),
        source_id: 7,
    };
    let entries = [
        entry(
            h(3, 1, "Premier\n# pas un titre", ""),
            "Un *billet*",
            Some("https://exemple.fr/b"),
        ),
        entry(h(2, 2, "Autre", "<script>x</script>"), "Second", None),
        entry(
            h(1, 1, "Deuxième passage", "ma note"),
            "Un *billet*",
            Some("https://exemple.fr/b"),
        ),
    ];
    let text = highlights_markdown(&entries, &[], Clock::new(NOW, 0));
    assert!(text.starts_with("# Mes surlignages\n\n3 surlignages · exporté le 17 décembre 2026"));
    assert!(
        text.contains(r"## [Un \*billet\*](<https://exemple.fr/b>)"),
        "{text}"
    );
    // Le passage tient sur une ligne : il ne peut pas devenir un titre.
    assert!(!text.lines().any(|l| l.starts_with("# pas")), "{text}");
    let first = text.find("Premier").unwrap();
    let second = text.find("Deuxième passage").unwrap();
    let other = text.find("## Second").unwrap();
    assert!(
        first < second && second < other,
        "groupés par article : {text}"
    );
    assert!(text.contains("Note : ma note"));
    assert!(!text.contains("<script>"), "{text}");

    let section = crate::markdown::highlights::article_highlights(&[h(1, 1, "Passage", "")]);
    assert_eq!(section, ["---", "## Mes surlignages", "> Passage"]);
    assert!(crate::markdown::highlights::article_highlights(&[]).is_empty());
}
