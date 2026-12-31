//! Réglages, mots-clés, règles, rappels, produits, surlignages et suivi des avis
//! entre plusieurs ordinateurs simulés.

use std::collections::BTreeSet;
use std::fs;

use super::file::{contents_name, file_name};
use super::marks_tests::{article, two_with};
use super::tests::{A, B, Pc, two};
use super::*;
use crate::alerts::keywords::KeywordMode;
use crate::alerts::rules::Rule;
use crate::db::{Reminder, Triage};
use crate::products::Package;

fn rule(word: &str) -> Rule {
    Rule {
        word: Some(word.into()),
        keep: true,
        ..Rule::default()
    }
}

fn packages(names: &[&str]) -> BTreeSet<Package> {
    names
        .iter()
        .filter_map(|n| Package::new("npm", n, "1.0.0"))
        .collect()
}

impl Pc {
    fn words(&self) -> Vec<(String, bool)> {
        let list = self.db().list_keywords().unwrap();
        list.into_iter().map(|k| (k.word, k.notify)).collect()
    }

    fn quotes(&self) -> Vec<(String, String)> {
        let mut list: Vec<_> = self
            .db()
            .all_highlights()
            .unwrap()
            .into_iter()
            .map(|h| (h.highlight.quote, h.highlight.note))
            .collect();
        list.sort();
        list
    }

    fn projects(&self) -> Vec<(String, Vec<String>)> {
        let db = self.db();
        let projects = db.watchlist().unwrap().projects;
        projects
            .into_iter()
            .map(|p| {
                let packages = db.project_packages(p.id).unwrap();
                (p.name, packages.into_iter().map(|p| p.name).collect())
            })
            .collect()
    }

    fn highlight(&self, title: &str, quote: &str) -> i64 {
        let article = self.article_id(title);
        let db = self.db();
        db.add_highlight(article, quote, "", 5).unwrap().unwrap().id
    }

    /// Passages croisés jusqu'à ce que tout soit arrivé.
    fn exchange(&self, other: &Pc, at: i64) {
        self.pass(at);
        other.pass(at + 1000);
        self.pass(at + 2000);
    }
}

#[test]
fn les_reglages_generaux_sont_communs() {
    let (_dir, mac, win) = two();
    let mut settings = mac.db().settings().unwrap();
    settings.refresh_interval_minutes = 60;
    settings.keep_read_days = 90;
    settings.load_images = true;
    settings.generic_user_agent = true;
    mac.db().save_settings(&settings).unwrap();
    mac.exchange(&win, 3000);
    let there = win.db().settings().unwrap();
    assert_eq!(there.refresh_interval_minutes, 60);
    assert_eq!(there.keep_read_days, 90);
    assert!(there.load_images);
    // Celui-là reste propre à chaque ordinateur.
    assert!(!there.generic_user_agent);
}

#[test]
fn les_mots_cles_passent_changent_et_disparaissent() {
    let (_dir, mac, win) = two();
    let id = mac
        .db()
        .insert_keyword("rust", KeywordMode::Watch, true, false)
        .unwrap();
    win.db()
        .insert_keyword("pub", KeywordMode::Mute, false, false)
        .unwrap();
    mac.exchange(&win, 3000);
    assert_eq!(mac.words(), win.words());
    assert_eq!(mac.words().len(), 2);
    // Changer un mot-clé : supprimé puis ajouté autrement.
    mac.db().delete_keyword(id).unwrap();
    mac.db()
        .insert_keyword("rust", KeywordMode::Watch, true, true)
        .unwrap();
    mac.exchange(&win, 6000);
    assert!(win.words().contains(&("rust".into(), true)));
    let id = win.db().list_keywords().unwrap()[0].id;
    win.db().delete_keyword(id).unwrap();
    win.exchange(&mac, 9000);
    assert_eq!(mac.words(), win.words());
    assert_eq!(mac.words().len(), 1);
}

#[test]
fn une_regle_retrouve_sa_source_et_sa_categorie() {
    let (_dir, mac, win) = two();
    // Les numéros diffèrent d'un ordinateur à l'autre.
    let (source, category) = {
        let id = mac.id(B).unwrap();
        let db = mac.db();
        (id, db.category_id_by_name("IA").unwrap().unwrap())
    };
    let on_source = Rule {
        source_id: Some(source),
        ..rule("a")
    };
    let on_category = Rule {
        category_id: Some(category),
        ..rule("b")
    };
    mac.db().insert_rule(&on_source).unwrap();
    mac.db().insert_rule(&on_category).unwrap();
    mac.exchange(&win, 3000);
    let id = win.id(B);
    let there = win.db().list_rules().unwrap();
    assert_eq!(there.len(), 2);
    let of = |w: &str| there.iter().find(|r| r.word.as_deref() == Some(w)).unwrap();
    assert_eq!(of("a").source_id, id);
    let category = win.db().category_id_by_name("IA").unwrap();
    assert_eq!(of("b").category_id, category);
    // Renommer la catégorie ne perd ni ne double la règle.
    let id = win.db().category_id_by_name("IA").unwrap().unwrap();
    win.db().rename_category(id, "Robots").unwrap();
    win.exchange(&mac, 6000);
    win.pass(9000);
    for pc in [&mac, &win] {
        let robots = pc.db().category_id_by_name("Robots").unwrap();
        let rules = pc.db().list_rules().unwrap();
        assert_eq!(rules.len(), 2);
        assert!(rules.iter().any(|r| r.category_id == robots));
    }
    // Et la suppression.
    let id = mac.db().list_rules().unwrap()[0].id;
    mac.db().delete_rule(id).unwrap();
    mac.exchange(&win, 12000);
    assert_eq!(win.db().list_rules().unwrap().len(), 1);
}

#[test]
fn une_regle_sans_sa_source_ne_vise_pas_tout() {
    let (dir, mac, _win) = two();
    let device = "00000000000000ff";
    let item = |feed: &str| {
        format!(
            r#"{{"kind":"rule","key":"aaaaaaaaaaaaaaaa","clock":1900000000000,"device":"{device}",
            "value":{{"feed":{feed},"category":null,"rule":{{"sourceId":null,"categoryId":null,
            "word":"x","wholeWord":false,"minSeverity":null,"markRead":true,"keep":false,
            "notify":false}}}}}}"#
        )
    };
    for feed in [r#""https://inconnue.example.com/""#, "null"] {
        fs::write(
            dir.path().join(file_name(device)),
            format!(
                r#"{{"format":"tayori-sync","version":1,"device":"{device}","name":"x",
                "writtenAt":1,"items":[{}]}}"#,
                item(feed)
            ),
        )
        .unwrap();
        mac.pass(3000);
        assert!(mac.errors().is_empty());
        // Source inconnue, puis clé qui ne dit pas la même chose que la valeur.
        assert!(mac.db().list_rules().unwrap().is_empty());
    }
}

#[test]
fn les_rappels_et_les_produits_passent() {
    let (_dir, mac, win) = two();
    let reminder = Reminder {
        series_id: 42,
        title: "Frieren".into(),
    };
    mac.db().add_reminder(&reminder, 1).unwrap();
    mac.db().add_product("Home Assistant").unwrap();
    win.db().add_product("Nginx").unwrap();
    mac.exchange(&win, 3000);
    assert_eq!(win.db().list_reminders().unwrap(), [reminder]);
    let labels = |pc: &Pc| -> Vec<String> {
        let list = pc.db().watchlist().unwrap().products;
        list.into_iter().map(|p| p.label).collect()
    };
    assert_eq!(labels(&mac), ["Home Assistant", "Nginx"]);
    assert_eq!(labels(&win), labels(&mac));
    win.db().delete_reminder(42).unwrap();
    let id = win.db().watchlist().unwrap().products[0].id;
    win.db().delete_product(id).unwrap();
    win.exchange(&mac, 6000);
    assert!(mac.db().list_reminders().unwrap().is_empty());
    assert_eq!(labels(&mac), ["Nginx"]);
}

#[test]
fn un_projet_arrive_avec_ses_dependances() {
    let (dir, mac, win) = two();
    mac.db()
        .save_project("tayori", &packages(&["react", "vite"]), 10)
        .unwrap();
    mac.exchange(&win, 3000);
    let expected = |names: &[&str]| {
        let names = names.iter().map(|n| (*n).to_owned()).collect();
        vec![("tayori".to_owned(), names)]
    };
    assert_eq!(win.projects(), expected(&["react", "vite"]));
    // Seul celui qui l'a importé le publie.
    let of = |pc: &Pc| {
        let device = pc.db().sync_get(SyncKey::Device).unwrap().unwrap();
        dir.path().join(contents_name(&device))
    };
    assert!(of(&mac).exists() && !of(&win).exists());
    // Un nouvel import, depuis l'autre.
    win.db()
        .save_project("tayori", &packages(&["react"]), 20)
        .unwrap();
    win.exchange(&mac, 6000);
    assert_eq!(mac.projects(), expected(&["react"]));
    let id = mac.db().watchlist().unwrap().projects[0].id;
    mac.db().delete_project(id).unwrap();
    mac.exchange(&win, 9000);
    assert!(win.projects().is_empty());
}

#[test]
fn un_projet_attend_le_fichier_principal() {
    let (dir, mac, _win) = two();
    mac.db()
        .save_project("tayori", &packages(&["react"]), 10)
        .unwrap();
    mac.pass(3000);
    let device = mac.db().sync_get(SyncKey::Device).unwrap().unwrap();
    let other = tempfile::tempdir().unwrap();
    let copy = |name: &str| fs::copy(dir.path().join(name), other.path().join(name)).unwrap();
    copy(&contents_name(&device));
    let new = Pc::joined("Neuf", other.path(), 4000);
    assert!(new.projects().is_empty());
    copy(&file_name(&device));
    new.pass(5000);
    assert_eq!(new.projects().len(), 1);
}

#[test]
fn les_surlignages_passent_avec_leur_note() {
    let (_dir, mac, win) = two_with(1);
    let id = mac.highlight("Article 0", "un passage");
    mac.exchange(&win, 3000);
    assert_eq!(win.quotes(), [("un passage".into(), String::new())]);
    mac.db().set_highlight_note(id, "à relire").unwrap();
    mac.exchange(&win, 6000);
    assert_eq!(win.quotes(), [("un passage".into(), "à relire".into())]);
    let there = win.db().all_highlights().unwrap()[0].highlight.id;
    win.db().delete_highlight(there).unwrap();
    win.exchange(&mac, 9000);
    assert!(mac.quotes().is_empty());
}

#[test]
fn un_surlignage_apporte_son_article_s_il_manque() {
    let (_dir, mac, win) = two();
    mac.receive(A, &[article(0)]);
    mac.highlight("Article 0", "Contenu");
    mac.exchange(&win, 3000);
    assert_eq!(win.quotes().len(), 1);
    let found = win.article("Article 0").unwrap();
    assert!(!found.is_kept && !found.is_read);
    let (content, _) = win.db().article_content(found.id).unwrap().unwrap();
    assert_eq!(content.as_deref(), Some("<p>Contenu 0</p>"));
}

#[test]
fn un_surlignage_attend_son_article() {
    let (dir, mac, _win) = two();
    mac.receive(A, &[article(0)]);
    mac.highlight("Article 0", "Contenu");
    mac.pass(3000);
    // Le second fichier n'est pas encore là : l'article vient du flux.
    let other = tempfile::tempdir().unwrap();
    let own = mac.own_file(dir.path());
    fs::copy(&own, other.path().join(own.file_name().unwrap())).unwrap();
    let new = Pc::joined("Neuf", other.path(), 4000);
    assert!(new.quotes().is_empty());
    new.pass(5000);
    new.receive(A, &[article(0)]);
    new.pass(6000);
    assert_eq!(new.quotes().len(), 1);
    // Une fois supprimé ici, il ne revient pas.
    let id = new.db().all_highlights().unwrap()[0].highlight.id;
    new.db().delete_highlight(id).unwrap();
    new.pass(7000);
    new.pass(8000);
    assert!(new.quotes().is_empty());
}

#[test]
fn les_surlignages_hors_bornes_sont_refuses() {
    let (dir, mac, _win) = two_with(1);
    let device = "00000000000000ff";
    let key = crate::db::mark_key("guid:g0");
    let long = "x".repeat(2001);
    let value = |quote: &str, created_at: &str| {
        let hash = crate::fingerprint::fnv1a([&key, quote, created_at].map(str::as_bytes));
        format!(
            r#"{{"kind":"highlight","key":"{hash}","clock":1900000000000,"device":"{device}",
            "value":{{"feed":"{A}","article":"{key}","quote":"{quote}","note":"","createdAt":{created_at}}}}}"#
        )
    };
    let items = [value(&long, "5"), value(" bord", "5"), value("bon", "-5")];
    let good = value("bon", "5");
    let bad_key = value("autre", "5").replace(r#""quote":"autre""#, r#""quote":"faux""#);
    fs::write(
        dir.path().join(file_name(device)),
        format!(
            r#"{{"format":"tayori-sync","version":1,"device":"{device}","name":"x","writtenAt":1,
            "items":[{},{good},{bad_key}]}}"#,
            items.join(",")
        ),
    )
    .unwrap();
    mac.pass(3000);
    assert!(mac.errors().is_empty(), "{:?}", mac.errors());
    mac.pass(4000);
    assert_eq!(mac.quotes(), [("bon".into(), String::new())]);
}

#[test]
fn le_suivi_des_avis_passe() {
    let (_dir, mac, win) = two_with(2);
    let triage = |pc: &Pc, title: &str| pc.article(title).unwrap().triage;
    let id = mac.article_id("Article 0");
    mac.db().set_triage(id, Some(Triage::Fixed)).unwrap();
    let id = win.article_id("Article 1");
    win.db().set_triage(id, Some(Triage::NotAffected)).unwrap();
    mac.exchange(&win, 3000);
    for pc in [&mac, &win] {
        assert_eq!(triage(pc, "Article 0"), Some(Triage::Fixed));
        assert_eq!(triage(pc, "Article 1"), Some(Triage::NotAffected));
    }
    let id = win.article_id("Article 0");
    win.db().set_triage(id, None).unwrap();
    win.exchange(&mac, 6000);
    assert_eq!(triage(&mac, "Article 0"), None);
}

#[test]
fn la_premiere_fusion_reunit_tout() {
    let dir = tempfile::tempdir().unwrap();
    let (mac, win) = (Pc::new("Mac"), Pc::new("Windows"));
    for pc in [&mac, &win] {
        pc.add(A, None);
        pc.receive(A, &[article(0)]);
        pc.db().add_product("Nginx").unwrap();
    }
    mac.db().insert_rule(&rule("a")).unwrap();
    win.db().insert_rule(&rule("b")).unwrap();
    win.highlight("Article 0", "ici");
    mac.db()
        .save_project("p", &packages(&["react"]), 1)
        .unwrap();
    win.db().save_project("p", &packages(&["vue"]), 2).unwrap();
    let mut settings = mac.db().settings().unwrap();
    settings.refresh_interval_minutes = 120;
    mac.db().save_settings(&settings).unwrap();
    enable(&mac.db, dir.path()).unwrap();
    enable(&win.db, dir.path()).unwrap();
    mac.exchange(&win, 0);
    assert_eq!(win.db().settings().unwrap().refresh_interval_minutes, 120);
    for pc in [&mac, &win] {
        assert_eq!(pc.db().list_rules().unwrap().len(), 2);
        assert_eq!(pc.quotes().len(), 1);
        assert_eq!(pc.db().watchlist().unwrap().products.len(), 1);
        // En double : celui du dossier l'emporte.
        assert_eq!(pc.projects(), [("p".to_owned(), vec!["react".to_owned()])]);
    }
    assert!(!mac.pass(9000).changed);
    assert!(!win.pass(9000).changed);
}

#[test]
fn ce_qui_est_propre_a_un_ordinateur_ne_part_pas() {
    let (dir, mac, _win) = two_with(1);
    {
        let db = mac.db();
        db.save_window_place("place-secrete").unwrap();
        db.set_has_claude_key(true).unwrap();
    }
    mac.pass(3000);
    let main = fs::read_to_string(mac.own_file(dir.path())).unwrap();
    for private in ["place-secrete", "claude", "palette", "savedSearch"] {
        assert!(!main.to_lowercase().contains(&private.to_lowercase()));
    }
}

#[test]
fn une_lecture_ne_fait_pas_relire_les_reglages() {
    let (_dir, mac, win) = two_with(1);
    let id = mac.article_id("Article 0");
    mac.db().set_read(id, true, 1).unwrap();
    mac.pass(3000);
    let read = win.pass(4000);
    assert!(read.changed && !read.items);
    mac.db().add_product("Nginx").unwrap();
    mac.pass(5000);
    let product = win.pass(6000);
    assert!(product.changed && product.items);
}
