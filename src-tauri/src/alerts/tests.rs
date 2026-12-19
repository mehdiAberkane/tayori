use std::sync::Mutex;

use super::keywords::{Keyword, KeywordMode, Marks, Matcher, fold, validate_word};
use super::notify::{
    LISTED_TITLES, MAX_LINE_CHARS, MAX_TITLE_CHARS, NewItem, Notice, plan, safe_line,
};
use super::*;
use crate::db::{Database, DbError, NewArticle, NewSource};

fn kw(word: &str, mode: KeywordMode, whole_word: bool, notify: bool) -> Keyword {
    Keyword {
        id: 0,
        word: word.to_owned(),
        mode,
        whole_word,
        notify,
    }
}

fn watch(word: &str) -> Keyword {
    kw(word, KeywordMode::Watch, false, false)
}

fn marks(keywords: &[Keyword], title: &str) -> Marks {
    Matcher::new(keywords).marks(title, None)
}

// --- Règle des mots-clés -------------------------------------------------------

#[test]
fn la_comparaison_ignore_casse_et_accents() {
    assert_eq!(
        fold("Énergie ÉLECTRIQUE à Noël"),
        "energie electrique a noel"
    );
    for title in ["Énergie solaire", "ENERGIE", "une énergie", "énergies"] {
        assert_eq!(
            marks(&[watch("energie")], title).watched,
            ["energie"],
            "{title}"
        );
    }
    // Et dans l'autre sens : un mot-clé accentué trouve un texte sans accent.
    assert_eq!(
        marks(&[watch("Énergie")], "energie verte").watched,
        ["Énergie"]
    );
}

#[test]
fn en_mot_entier_le_mot_cle_ne_touche_ni_lettre_ni_chiffre() {
    let cve = [kw("CVE", KeywordMode::Watch, true, false)];
    for title in ["CVE-2026-1234 corrigée", "Une CVE critique", "(CVE)", "cve"] {
        assert_eq!(marks(&cve, title).watched, ["CVE"], "{title}");
    }
    for title in ["Les CVEs du mois", "XCVE", "CVE2"] {
        assert!(marks(&cve, title).watched.is_empty(), "{title}");
    }
    // Plusieurs occurrences : une seule suffit.
    assert_eq!(marks(&cve, "CVEs et CVE").watched, ["CVE"]);
}

#[test]
fn sans_mot_entier_le_mot_cle_peut_etre_n_importe_ou() {
    assert_eq!(
        marks(&[watch("tauri")], "Les nouveautés de TauriConf").watched,
        ["tauri"]
    );
    // Japonais : pas d'espaces entre les mots.
    assert_eq!(
        marks(&[watch("進撃の巨人")], "新作「進撃の巨人」発表").watched,
        ["進撃の巨人"]
    );
}

#[test]
fn le_resume_compte_aussi() {
    let m = Matcher::new(&[watch("rust")]).marks("Titre", Some("Écrit en Rust"));
    assert_eq!(m.watched, ["rust"]);
}

#[test]
fn un_mot_cle_masque_replie_l_article() {
    let keywords = [
        watch("tauri"),
        kw("sponsorisé", KeywordMode::Mute, false, false),
        kw("pub", KeywordMode::Mute, true, false),
    ];
    let m = marks(&keywords, "Tauri 3 — article SPONSORISE");
    assert_eq!(m.watched, ["tauri"]);
    assert_eq!(m.muted_by.as_deref(), Some("sponsorisé"));
    // Mot entier : « publication » n'est pas masqué par « pub ».
    assert_eq!(marks(&keywords, "Publication").muted_by, None);
    assert_eq!(marks(&keywords, "Une pub").muted_by.as_deref(), Some("pub"));
}

#[test]
fn seuls_les_mots_cles_suivis_qui_le_demandent_notifient() {
    let keywords = [watch("rust"), kw("cve", KeywordMode::Watch, false, true)];
    assert!(!marks(&keywords, "Rust 2").notify);
    assert!(marks(&keywords, "Une CVE dans Rust").notify);
    assert!(Matcher::new(&[]).marks("tout", None) == Marks::default());
}

#[test]
fn un_mot_cle_saisi_est_verifie() {
    assert_eq!(
        validate_word("  Attack   on Titan "),
        Ok("Attack on Titan".to_owned())
    );
    assert!(validate_word("   ").is_err());
    assert!(validate_word(&"a".repeat(keywords::MAX_KEYWORD_CHARS + 1)).is_err());
    assert!(validate_word("a\u{0}b").is_err());
}

// --- Regroupement des notifications --------------------------------------------

fn item(title: &str, source: &str, notifies: bool) -> NewItem {
    NewItem {
        title: title.to_owned(),
        summary: None,
        source_title: source.to_owned(),
        source_notifies: notifies,
        rule_notifies: false,
        products: Vec::new(),
    }
}

#[test]
fn rien_n_est_annonce_par_defaut() {
    let items = [item("Un", "Blog", false), item("Deux", "Blog", false)];
    assert_eq!(plan(&items, &Matcher::default()), None);
    assert_eq!(plan(&[], &Matcher::default()), None);
}

#[test]
fn un_seul_article_donne_sa_source_et_son_titre() {
    let items = [
        item("Nouvelle version", "Blog Tauri", true),
        item("Autre", "Muet", false),
    ];
    assert_eq!(
        plan(&items, &Matcher::default()),
        Some(Notice {
            title: "Blog Tauri".to_owned(),
            body: "Nouvelle version".to_owned(),
        })
    );
}

#[test]
fn dix_articles_donnent_une_seule_notification() {
    let items: Vec<NewItem> = (1..=10)
        .map(|i| item(&format!("Article {i}"), "Blog", true))
        .collect();
    let notice = plan(&items, &Matcher::default()).unwrap();
    assert_eq!(notice.title, "10 nouveaux articles");
    let lines: Vec<&str> = notice.body.lines().collect();
    assert_eq!(lines.len(), LISTED_TITLES + 1);
    assert_eq!(lines[..3], ["Article 1", "Article 2", "Article 3"]);
    assert_eq!(lines[3], "… et 7 autres");

    let two = plan(&items[..LISTED_TITLES + 1], &Matcher::default()).unwrap();
    assert_eq!(two.body.lines().last(), Some("… et 1 autre"));
}

#[test]
fn un_mot_cle_qui_notifie_passe_outre_une_source_muette() {
    let matcher = Matcher::new(&[kw("CVE", KeywordMode::Watch, true, true)]);
    let items = [
        item("CVE-2026-1 dans OpenSSL", "Sécu", false),
        item("Rien", "Sécu", false),
    ];
    assert_eq!(
        plan(&items, &matcher),
        Some(Notice {
            title: "« CVE » · Sécu".to_owned(),
            body: "CVE-2026-1 dans OpenSSL".to_owned(),
        })
    );
    let items = [item("CVE-1", "Sécu", false), item("Billet", "Blog", true)];
    assert_eq!(
        plan(&items, &matcher).unwrap().title,
        "2 nouveaux articles (mots-clés : 1)"
    );
}

#[test]
fn un_article_masque_n_est_jamais_annonce() {
    let matcher = Matcher::new(&[
        kw("CVE", KeywordMode::Watch, false, true),
        kw("sponsorisé", KeywordMode::Mute, false, false),
    ]);
    let items = [
        item("CVE sponsorisé", "Sécu", true),
        item("Pub sponsorisé", "Blog", true),
    ];
    assert_eq!(plan(&items, &matcher), None);
}

#[test]
fn le_texte_d_une_notification_est_du_texte_brut_tronque() {
    // Contrôles, inversion de sens, largeur nulle : retirés ; espaces regroupés.
    assert_eq!(
        safe_line("Un\u{0}\ttitre\u{202E}gnp.exe\u{200B}  ici\n", 100),
        "Un titregnp.exe ici"
    );
    let long = "é".repeat(MAX_LINE_CHARS * 2);
    let items = [item(&long, &"S".repeat(200), true)];
    let notice = plan(&items, &Matcher::default()).unwrap();
    assert_eq!(notice.body.chars().count(), MAX_LINE_CHARS);
    assert!(notice.body.ends_with('…'));
    assert_eq!(notice.title.chars().count(), MAX_TITLE_CHARS);
    // Le HTML d'un flux reste du texte (le système l'affiche tel quel).
    let html = [item("<b>gras</b> & <script>x</script>", "Blog", true)];
    assert_eq!(
        plan(&html, &Matcher::default()).unwrap().body,
        "<b>gras</b> & <script>x</script>"
    );
    // Un titre vide.
    assert_eq!(
        plan(&[item("  ", "Blog", true)], &Matcher::default())
            .unwrap()
            .body,
        "(sans titre)"
    );
}

// --- Base et suivi d'un passage --------------------------------------------------

const NOW: i64 = 1_765_000_000;

fn article(guid: &str, title: &str) -> NewArticle {
    NewArticle {
        guid: Some(guid.to_owned()),
        title: title.to_owned(),
        ..NewArticle::default()
    }
}

fn db_with_source(notify: bool) -> (Database, i64) {
    let db = Database::open_in_memory().unwrap();
    let id = db
        .insert_source(
            &NewSource {
                feed_url: "https://exemple.fr/feed".to_owned(),
                site_url: None,
                title: "Blog".to_owned(),
                category_id: None,
                link_selector: None,
            },
            NOW,
        )
        .unwrap();
    db.set_source_notify(id, notify).unwrap();
    (db, id)
}

#[test]
fn les_mots_cles_sont_enregistres_sans_doublon() {
    let (db, _) = db_with_source(false);
    db.insert_keyword("CVE", KeywordMode::Watch, true, true)
        .unwrap();
    db.insert_keyword("pub", KeywordMode::Mute, true, true)
        .unwrap();
    // Le même mot peut être suivi et masqué, mais pas deux fois suivi.
    db.insert_keyword("CVE", KeywordMode::Mute, false, false)
        .unwrap();
    assert!(matches!(
        db.insert_keyword("CVE", KeywordMode::Watch, false, false),
        Err(DbError::KeywordAlreadyExists)
    ));
    let list = db.list_keywords().unwrap();
    assert_eq!(list.len(), 3);
    let pubs = list.iter().find(|k| k.word == "pub").unwrap();
    // Un mot-clé masqué ne notifie jamais.
    assert!(!pubs.notify);
    assert!(db.delete_keyword(pubs.id).unwrap());
    assert_eq!(db.count_keywords().unwrap(), 2);
}

#[test]
fn une_categorie_qui_notifie_vaut_pour_ses_sources() {
    let (mut db, id) = db_with_source(false);
    let cat = db.insert_category("Sécu", None).unwrap();
    db.set_source_category(id, Some(cat)).unwrap();
    db.insert_articles(id, &[article("1", "Un")], NOW).unwrap();
    assert!(!db.new_items_after(0, 10).unwrap()[0].source_notifies);
    assert!(db.set_category_notify(cat, true).unwrap());
    assert!(db.new_items_after(0, 10).unwrap()[0].source_notifies);
    assert!(db.get_category(cat).unwrap().unwrap().notify);
}

#[test]
fn le_suivi_d_un_passage_n_annonce_que_les_nouveaux_articles_non_lus() {
    let (mut db, id) = db_with_source(true);
    db.insert_articles(id, &[article("ancien", "Ancien")], NOW)
        .unwrap();
    let db = Mutex::new(db);
    let watcher = Watcher::default();

    watcher.start(&db);
    {
        let mut db = db.lock().unwrap();
        db.insert_articles(
            id,
            &[article("a", "Nouveau A"), article("b", "Nouveau B")],
            NOW + 1,
        )
        .unwrap();
        // Lu pendant le passage : pas annoncé.
        let lu = db.list_articles(Some(id), 10).unwrap();
        let b = lu.iter().find(|a| a.title == "Nouveau B").unwrap().id;
        db.set_read(b, true, NOW).unwrap();
    }
    assert_eq!(
        watcher.finish(&db),
        Some(Notice {
            title: "Blog".to_owned(),
            body: "Nouveau A".to_owned(),
        })
    );
    // Rien de nouveau au passage suivant.
    watcher.start(&db);
    assert_eq!(watcher.finish(&db), None);
}

#[test]
fn une_source_muette_ne_notifie_pas() {
    let (db, id) = db_with_source(false);
    let db = Mutex::new(db);
    let watcher = Watcher::default();
    watcher.start(&db);
    db.lock()
        .unwrap()
        .insert_articles(id, &[article("a", "Nouveau")], NOW)
        .unwrap();
    assert_eq!(watcher.finish(&db), None);
}

#[test]
fn les_produits_surveilles_passent_avant_les_autres_articles() {
    let mut items: Vec<NewItem> = (1..=4)
        .map(|n| item(&format!("Article {n}"), "Blog", true))
        .collect();
    items[3].products = vec!["tar 7.5.2".to_owned()];
    let notice = plan(&items, &Matcher::default()).unwrap();
    assert_eq!(notice.title, "4 nouveaux articles (vos produits : 1)");
    assert!(notice.body.starts_with("Article 4\n"), "{}", notice.body);
}
