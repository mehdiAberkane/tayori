use std::sync::Mutex;

use super::*;
use crate::alerts::Watcher;
use crate::alerts::keywords::KeywordMode;
use crate::db::{Article, Database, MAX_ARTICLES_PER_SOURCE, NewArticle, NewSource};
use crate::kinds::vulns::Advisory;

const NOW: i64 = 1_797_508_800;

fn on_word(word: &str) -> Rule {
    Rule {
        word: Some(word.to_owned()),
        keep: true,
        ..Rule::default()
    }
}

fn outcome(rule: &Rule, title: &str, severity: Option<Severity>) -> Outcome {
    RuleSet::new(vec![rule.clone()], 1, Some(10)).outcome(title, None, severity, None)
}

#[test]
fn une_regle_saisie_est_verifiee() {
    let ok = Rule {
        id: 7,
        word: Some("  faille   critique ".to_owned()),
        ..on_word("")
    };
    let saved = ok.validated().unwrap();
    assert_eq!(
        (saved.id, saved.word.as_deref()),
        (0, Some("faille critique"))
    );

    let scoped = |source_id, category_id| Rule {
        source_id,
        category_id,
        ..on_word("x")
    };
    for (rule, reason) in [
        (on_word("  "), "condition"),
        (
            Rule {
                keep: false,
                ..on_word("x")
            },
            "action",
        ),
        (scoped(Some(1), Some(2)), "pas les deux"),
        (
            Rule {
                mark_read: true,
                notify: true,
                ..on_word("x")
            },
            "pas notifié",
        ),
        (on_word(&"x".repeat(101)), "trop long"),
    ] {
        let error = rule.validated().unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
}

#[test]
fn toutes_les_conditions_comptent() {
    let rule = Rule {
        source_id: Some(1),
        min_severity: Some(Severity::High),
        ..on_word("Énergie")
    };
    let kept = |title, severity| outcome(&rule, title, severity).keep;
    assert!(kept("crise de l'energie", Some(Severity::High)));
    assert!(kept("ENERGIE", Some(Severity::Critical)));
    assert!(!kept("ENERGIE", Some(Severity::Medium)));
    assert!(!kept("ENERGIE", None));
    assert!(!kept("autre", Some(Severity::Critical)));

    let whole = Rule {
        whole_word: true,
        ..on_word("cve")
    };
    assert!(outcome(&whole, "CVE-2026-1", None).keep);
    assert!(!outcome(&whole, "Les CVEs", None).keep);
}

#[test]
fn une_regle_ne_vise_que_sa_source_ou_sa_categorie() {
    let applies = |source_id, category_id, category| {
        let rule = Rule {
            source_id,
            category_id,
            ..on_word("x")
        };
        !RuleSet::new(vec![rule], 1, category).is_empty()
    };
    assert!(applies(None, None, None));
    assert!(applies(Some(1), None, None));
    assert!(!applies(Some(2), None, None));
    assert!(applies(None, Some(10), Some(10)));
    assert!(!applies(None, Some(10), Some(11)));
    assert!(!applies(None, Some(10), None));
}

#[test]
fn les_actions_de_plusieurs_regles_s_ajoutent() {
    let read = Rule {
        keep: false,
        mark_read: true,
        ..on_word("b")
    };
    let set = RuleSet::new(vec![on_word("a"), read], 1, None);
    let all = set.outcome("a b", None, None, None);
    assert!(all.keep && all.mark_read && !all.notify);
    assert_eq!(
        set.outcome("c", Some("B"), None, None),
        Outcome {
            mark_read: true,
            ..Outcome::default()
        }
    );
}

// --- Passage complet -----------------------------------------------------------

fn db() -> (Database, i64, i64) {
    let db = Database::open_in_memory().unwrap();
    let add = |url: &str| {
        let source = NewSource {
            feed_url: url.to_owned(),
            site_url: None,
            title: "Blog".to_owned(),
            category_id: None,
            link_selector: None,
        };
        db.insert_source(&source, NOW).unwrap()
    };
    let (a, b) = (add("https://a.fr/feed"), add("https://b.fr/feed"));
    (db, a, b)
}

fn article(title: &str) -> NewArticle {
    NewArticle {
        guid: Some(title.to_owned()),
        title: title.to_owned(),
        ..NewArticle::default()
    }
}

fn scored(severity: Option<Severity>) -> NewArticle {
    NewArticle {
        advisory: Some(Advisory {
            severity,
            ..Advisory::default()
        }),
        ..article("CVE-2026-1")
    }
}

/// Reçoit des articles comme une actualisation.
fn receive(db: &mut Database, source: i64, articles: &[NewArticle]) {
    let pass = db.prepare_rules(source).unwrap();
    db.insert_articles(source, articles, NOW).unwrap();
    if let Some(pass) = pass {
        db.apply_rules(source, &pass).unwrap();
    }
}

fn find(db: &Database, source: i64, title: &str) -> Article {
    let all = db.list_articles(Some(source), 100).unwrap();
    all.into_iter().find(|a| a.title == title).unwrap()
}

#[test]
fn une_source_et_un_mot_gardent_et_notifient_les_nouveaux_articles() {
    let (mut db, a, b) = db();
    receive(&mut db, a, &[article("Ancien Tauri")]);
    let rule = Rule {
        source_id: Some(a),
        notify: true,
        ..on_word("tauri")
    };
    db.insert_rule(&rule).unwrap();
    let db = Mutex::new(db);
    let watcher = Watcher::default();
    watcher.start(&db);
    {
        let mut db = db.lock().unwrap();
        receive(
            &mut db,
            a,
            &[
                article("Ancien Tauri"),
                article("Tauri 3"),
                article("Autre"),
            ],
        );
        receive(&mut db, b, &[article("Tauri ailleurs")]);
        assert!(find(&db, a, "Tauri 3").is_kept);
        assert!(!find(&db, a, "Autre").is_kept);
        assert!(!find(&db, a, "Ancien Tauri").is_kept, "déjà reçu");
        assert!(!find(&db, b, "Tauri ailleurs").is_kept);
        // Ce que l'utilisateur défait n'est pas refait au passage suivant.
        db.set_kept(find(&db, a, "Tauri 3").id, false).unwrap();
        receive(&mut db, a, &[article("Tauri 3")]);
        assert!(!find(&db, a, "Tauri 3").is_kept);
    }
    let notice = watcher.finish(&db).unwrap();
    assert_eq!(
        (notice.title.as_str(), notice.body.as_str()),
        ("Blog", "Tauri 3")
    );
    assert_eq!(watcher.finish(&db), None, "une seule fois");
}

#[test]
fn lu_masque_ou_recu_sous_les_yeux_n_est_pas_annonce() {
    let (mut db, a, _) = db();
    db.insert_rule(&Rule {
        notify: true,
        ..on_word("x")
    })
    .unwrap();
    db.insert_rule(&Rule {
        mark_read: true,
        keep: false,
        ..on_word("lu")
    })
    .unwrap();
    db.insert_keyword("pub", KeywordMode::Mute, false, false)
        .unwrap();
    // Actualisation demandée, avant le passage automatique.
    receive(&mut db, a, &[article("x demandé")]);
    let db = Mutex::new(db);
    let watcher = Watcher::default();
    watcher.start(&db);
    receive(
        &mut db.lock().unwrap(),
        a,
        &[article("x lu"), article("x pub")],
    );
    assert!(find(&db.lock().unwrap(), a, "x lu").is_read);
    assert_eq!(watcher.finish(&db), None);
}

#[test]
fn une_severite_arrivee_apres_coup_declenche_la_regle_une_fois() {
    let (mut db, a, _) = db();
    let severe = Rule {
        min_severity: Some(Severity::High),
        notify: true,
        ..Rule::default()
    };
    db.insert_rule(&severe).unwrap();
    db.insert_rule(&on_word("cve")).unwrap();
    receive(&mut db, a, &[scored(None)]);
    let id = find(&db, a, "CVE-2026-1").id;
    db.set_kept(id, false).unwrap();
    let db = Mutex::new(db);
    let watcher = Watcher::default();
    let pass = |severity| {
        watcher.start(&db);
        receive(&mut db.lock().unwrap(), a, &[scored(severity)]);
        watcher.finish(&db).is_some()
    };
    assert!(!pass(Some(Severity::Medium)));
    assert!(pass(Some(Severity::High)));
    assert!(!pass(Some(Severity::High)));
    assert!(!pass(Some(Severity::Critical)), "déjà vraie avant");
    // La règle sans sévérité s'était déjà appliquée à l'arrivée.
    assert!(!find(&db.lock().unwrap(), a, "CVE-2026-1").is_kept);
}

#[test]
fn les_articles_gardes_par_une_regle_sont_bornes() {
    let (mut db, a, _) = db();
    db.insert_rule(&on_word("article")).unwrap();
    let many: Vec<_> = (0..MAX_KEPT_PER_SOURCE + 20)
        .map(|n| article(&format!("article {n}")))
        .collect();
    receive(&mut db, a, &many);
    assert_eq!(
        db.unread_counts().unwrap().kept,
        u64::from(MAX_KEPT_PER_SOURCE)
    );
    receive(&mut db, a, &[article("article de plus")]);
    assert!(!find(&db, a, "article de plus").is_kept);
    const { assert!(MAX_KEPT_PER_SOURCE < MAX_ARTICLES_PER_SOURCE) };
}

#[test]
fn une_regle_disparait_avec_sa_source_ou_sa_categorie() {
    let (db, a, _) = db();
    let category = db.insert_category("Sécu", None).unwrap();
    let of_source = Rule {
        source_id: Some(a),
        ..on_word("x")
    };
    let of_category = Rule {
        category_id: Some(category),
        ..on_word("y")
    };
    let everywhere = on_word("z");
    for rule in [&of_source, &of_category, &everywhere] {
        db.insert_rule(rule).unwrap();
    }
    assert!(
        db.insert_rule(&Rule {
            source_id: Some(99),
            ..on_word("x")
        })
        .is_err()
    );
    db.delete_source(a).unwrap();
    db.delete_category(category).unwrap();
    let left = db.list_rules().unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].word.as_deref(), Some("z"));
    assert!(db.delete_rule(left[0].id).unwrap());
    assert!(db.list_rules().unwrap().is_empty());
}
