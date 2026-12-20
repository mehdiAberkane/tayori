use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use url::Url;

use super::*;
use crate::db::{Release, Reminder};

const NOW: i64 = 1_797_250_000;
const HOUR: i64 = 3600;

/// Faux AniList : rend les réponses dans l'ordre et note les demandes.
#[derive(Default)]
struct Fake {
    answers: Vec<Result<Value, NetError>>,
    next: AtomicUsize,
    asked: Mutex<Vec<(String, Value)>>,
}

impl Fake {
    fn new(answers: Vec<Result<Value, NetError>>) -> Self {
        Self {
            answers,
            ..Self::default()
        }
    }

    fn count(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

impl PostJson for Fake {
    async fn post_json(&self, url: &Url, body: &Value, _max: usize) -> Result<Vec<u8>, NetError> {
        self.asked
            .lock()
            .unwrap()
            .push((url.to_string(), body.clone()));
        let n = self.next.fetch_add(1, Ordering::SeqCst);
        // Au-delà de la liste, la dernière réponse se répète.
        let answer = self.answers.get(n).or(self.answers.last()).unwrap();
        answer.clone().map(|v| v.to_string().into_bytes())
    }
}

fn page(schedules: &[Value], more: bool) -> Value {
    json!({ "data": { "Page": {
        "pageInfo": { "hasNextPage": more }, "airingSchedules": schedules
    }}})
}

fn schedule(id: i64, series: i64, title: &str, at: i64) -> Value {
    json!({ "id": id, "episode": 5, "airingAt": at, "media": {
        "id": series, "episodes": 12, "isAdult": false,
        "title": { "romaji": title, "english": null, "native": "題" }
    }})
}

fn enabled() -> Mutex<Database> {
    let mut db = Database::open_in_memory().unwrap();
    db.set_agenda_enabled(true).unwrap();
    Mutex::new(db)
}

/// Début du jour local de `NOW`.
fn today(db: &Mutex<Database>) -> i64 {
    lock(db).local_days(NOW, DAYS).unwrap().0
}

fn remind(db: &Mutex<Database>, series_id: i64) {
    let reminder = Reminder {
        series_id,
        title: format!("Série {series_id}"),
    };
    assert!(lock(db).add_reminder(&reminder, NOW).unwrap());
}

fn item(id: i64, series_id: i64, title: &str, airs_at: i64) -> Release {
    Release {
        id,
        series_id,
        title: title.to_owned(),
        alt_title: None,
        episode: Some(5),
        episodes: None,
        airs_at,
        cover: None,
    }
}

// --- AniList ------------------------------------------------------------------

#[tokio::test]
async fn la_semaine_est_lue_page_par_page() {
    let net = Fake::new(vec![
        Ok(page(&[schedule(1, 10, "Un", 100)], true)),
        Ok(page(&[schedule(2, 20, "Deux", 199)], false)),
    ]);
    let found = anilist::releases(&net, 100, 200).await.unwrap();
    assert_eq!(found.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 2]);
    assert_eq!((found[0].episode, found[0].episodes), (Some(5), Some(12)));
    let asked = net.asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0].0, "https://graphql.anilist.co/");
    // Les bornes d'AniList sont exclues.
    assert_eq!(
        asked[1].1["variables"],
        json!({ "page": 2, "perPage": 50, "from": 99, "to": 200 })
    );
}

// TAY-70 : l'adresse de l'affiche n'est gardée que si elle est sur le site
// d'images d'AniList ; la fenêtre ne voit que son existence.
#[tokio::test]
async fn l_affiche_n_est_gardee_que_sur_le_site_d_images_d_anilist() {
    let cover = "https://s4.anilist.co/file/anilistcdn/media/anime/cover/small/bx10-a.jpg";
    let with = |id, raw: Value| {
        let mut s = schedule(id, id * 10, "Série", 100);
        s["media"]["coverImage"] = json!({ "medium": raw });
        s
    };
    let net = Fake::new(vec![Ok(page(
        &[
            with(1, json!(cover)),
            with(2, json!("https://exemple.fr/a.jpg")),
            with(3, Value::Null),
            schedule(4, 40, "Sans affiche", 100),
        ],
        false,
    ))]);
    let found = anilist::releases(&net, 100, 200).await.unwrap();
    let covers: Vec<_> = found.iter().map(|r| r.cover.as_deref()).collect();
    assert_eq!(covers, [Some(cover), None, None, None]);
    let asked = &net.asked.lock().unwrap()[0].1;
    assert!(
        asked["query"]
            .as_str()
            .unwrap()
            .contains("coverImage { medium }")
    );

    let db = enabled();
    lock(&db).save_releases(&found, NOW).unwrap();
    let mut listed = lock(&db).list_releases(0).unwrap();
    listed.sort_by_key(|r| r.id);
    assert_eq!(listed[0].cover.as_deref(), Some(cover));
    assert_eq!(lock(&db).series_cover(10).unwrap().as_deref(), Some(cover));
    assert_eq!(lock(&db).series_cover(20).unwrap(), None);
    assert_eq!(lock(&db).series_cover(999).unwrap(), None);
    let shown = serde_json::to_value(&listed[..2]).unwrap();
    assert_eq!(shown[0]["hasCover"], json!(true));
    assert_eq!(shown[1]["hasCover"], json!(false));
    assert!(shown[0].get("cover").is_none(), "l'adresse reste côté Rust");
}

#[tokio::test]
async fn le_nombre_de_demandes_est_borne() {
    let net = Fake::new(vec![Ok(page(&[schedule(1, 10, "Un", 100)], true))]);
    anilist::releases(&net, 100, 200).await.unwrap();
    assert_eq!(net.count(), anilist::MAX_PAGES as usize);
}

#[tokio::test]
async fn ce_que_dit_anilist_est_filtre_et_nettoye() {
    let mut adult = schedule(2, 20, "Adulte", 100);
    adult["media"]["isAdult"] = json!(true);
    let mut unsure = schedule(3, 30, "Sans mention", 100);
    unsure["media"]["isAdult"] = Value::Null;
    let mut untitled = schedule(4, 40, " ", 100);
    untitled["media"]["title"]["native"] = Value::Null;
    let mut english = schedule(5, 50, "Le titre", 100);
    english["media"]["title"]["english"] = json!("The title");
    let mut same = schedule(6, 60, "Pareil", 100);
    same["media"]["title"]["english"] = json!("PAREIL");
    let evil = schedule(
        7,
        70,
        &"<img src=x onerror=a()>Titre <b>gras</b> ".repeat(50),
        100,
    );
    let answer = page(
        &[
            adult,
            unsure,
            untitled,
            english,
            same,
            evil,
            schedule(8, 80, "Hors semaine", 200),
            schedule(9, -1, "Faux numéro", 100),
            schedule(10, 100, "", 100),
            Value::Null,
        ],
        false,
    );
    let found = anilist::releases(&Fake::new(vec![Ok(answer)]), 100, 200)
        .await
        .unwrap();
    assert_eq!(
        found.iter().map(|r| r.id).collect::<Vec<_>>(),
        [5, 6, 7, 10]
    );
    assert_eq!(found[0].alt_title.as_deref(), Some("The title"));
    assert_eq!(found[1].alt_title, None);
    assert!(found[2].title.starts_with("Titre gras") && !found[2].title.contains('<'));
    assert!(found[2].title.chars().count() <= 200);
    assert_eq!(found[3].title, "題", "à défaut, le titre d'origine");
}

#[tokio::test]
async fn une_erreur_avec_un_statut_200_est_une_erreur() {
    for answer in [
        json!({ "data": null, "errors": [{ "message": "panne" }] }),
        json!([]),
    ] {
        assert!(
            anilist::releases(&Fake::new(vec![Ok(answer)]), 0, 1)
                .await
                .is_err()
        );
    }
}

#[test]
fn l_adresse_d_une_serie_est_faite_d_un_numero() {
    assert_eq!(anilist::series_url(42), "https://anilist.co/anime/42");
}

// --- Demandes -----------------------------------------------------------------

#[tokio::test]
async fn coupe_par_defaut_rien_n_est_demande() {
    let db = Mutex::new(Database::open_in_memory().unwrap());
    let net = Fake::default();
    assert!(!refresh(&Agenda::default(), &net, &db, NOW).await);
    assert_eq!(net.count(), 0);
}

#[tokio::test]
async fn la_semaine_est_redemandee_toutes_les_six_heures() {
    let db = enabled();
    let start = today(&db);
    let agenda = Agenda::default();
    let net = Fake::new(vec![Ok(page(&[schedule(1, 10, "Un", start)], false))]);
    assert!(refresh(&agenda, &net, &db, NOW).await);
    assert!(!refresh(&agenda, &net, &db, NOW + REFRESH_EVERY_SECS - 1).await);
    assert_eq!(net.count(), 1);
    // Une réponse plus récente remplace tout : la sortie retirée disparaît.
    let net = Fake::new(vec![Ok(page(&[schedule(2, 20, "Deux", start + 1)], false))]);
    assert!(refresh(&agenda, &net, &db, NOW + REFRESH_EVERY_SECS).await);
    let kept = lock(&db).list_releases(0).unwrap();
    assert_eq!(kept.iter().map(|r| r.id).collect::<Vec<_>>(), [2]);
    // Coupé, il ne reste rien.
    lock(&db).set_agenda_enabled(false).unwrap();
    assert!(lock(&db).list_releases(0).unwrap().is_empty());
    assert_eq!(lock(&db).agenda_status().unwrap().fetched_at, None);
}

#[tokio::test]
async fn apres_un_echec_on_attend_et_la_semaine_reste() {
    let db = enabled();
    let start = today(&db);
    let agenda = Agenda::default();
    let ok = || Ok(page(&[schedule(1, 10, "Un", start)], false));
    refresh(&agenda, &Fake::new(vec![ok()]), &db, NOW).await;

    let later = NOW + REFRESH_EVERY_SECS;
    let down = Fake::new(vec![Err(NetError::HttpStatus(403))]);
    assert!(refresh(&agenda, &down, &db, later).await);
    assert_eq!(
        agenda.error().as_deref(),
        Some("AniList est momentanément indisponible")
    );
    assert_eq!(lock(&db).list_releases(0).unwrap().len(), 1);
    assert!(!refresh(&agenda, &down, &db, later + RETRY_AFTER_SECS - 1).await);
    assert_eq!(down.count(), 1);

    // Le site peut demander plus.
    let later = later + RETRY_AFTER_SECS;
    let busy = Fake::new(vec![Err(NetError::RetryLater { after_secs: 7200 })]);
    assert!(refresh(&agenda, &busy, &db, later).await);
    assert!(!refresh(&agenda, &busy, &db, later + 7199).await);
    assert!(refresh(&agenda, &Fake::new(vec![ok()]), &db, later + 7200).await);
    assert_eq!(agenda.error(), None);
}

#[tokio::test]
async fn coupe_pendant_la_demande_rien_n_est_garde() {
    struct Off<'a>(&'a Mutex<Database>, Value);
    impl PostJson for Off<'_> {
        async fn post_json(&self, _: &Url, _: &Value, _: usize) -> Result<Vec<u8>, NetError> {
            lock(self.0).set_agenda_enabled(false).unwrap();
            Ok(self.1.to_string().into_bytes())
        }
    }
    let db = enabled();
    let answer = page(&[schedule(1, 10, "Un", today(&db))], false);
    assert!(!refresh(&Agenda::default(), &Off(&db, answer), &db, NOW).await);
    assert!(lock(&db).list_releases(0).unwrap().is_empty());
}

#[tokio::test]
async fn activer_l_agenda_reveille_la_boucle() {
    let agenda = Agenda::default();
    agenda.restart();
    tokio::time::timeout(Duration::from_secs(5), agenda.next(true))
        .await
        .unwrap();
}

/// Coupé, l'agenda ne se réveille plus toutes les minutes : seulement quand on
/// l'active (TAY-61).
#[tokio::test]
async fn coupe_l_agenda_attend_d_etre_active() {
    let agenda = std::sync::Arc::new(Agenda::default());
    let waiting = tokio::spawn({
        let agenda = std::sync::Arc::clone(&agenda);
        async move { agenda.next(false).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!waiting.is_finished());
    agenda.restart();
    tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .unwrap()
        .unwrap();
    assert!(!is_enabled(&Mutex::new(
        Database::open_in_memory().unwrap()
    )));
    assert!(is_enabled(&enabled()));
}

// --- Rappels ------------------------------------------------------------------

#[test]
fn les_sorties_du_jour_sont_annoncees_une_fois_a_partir_de_huit_heures() {
    let db = enabled();
    let start = today(&db);
    let week = [
        item(1, 10, "Soir", start + 20 * HOUR),
        item(2, 20, "Matin", start + 9 * HOUR),
        item(3, 30, "Sans rappel", start + 10 * HOUR),
        item(4, 10, "Demain", start + 30 * HOUR),
    ];
    lock(&db).save_releases(&week, start).unwrap();
    remind(&db, 10);
    remind(&db, 20);
    assert_eq!(notice(&db, start + 8 * HOUR - 1), None);
    let shown = notice(&db, start + 8 * HOUR).unwrap();
    assert_eq!(shown.title, "2 sorties aujourd'hui");
    assert_eq!(
        shown.body,
        "09:00 · Matin, épisode 5\n20:00 · Soir, épisode 5"
    );
    assert_eq!(notice(&db, start + 9 * HOUR), None);
    // La semaine reçue à nouveau ne répète pas l'annonce…
    lock(&db).save_releases(&week, start + 10 * HOUR).unwrap();
    assert_eq!(notice(&db, start + 10 * HOUR), None);
    // … mais une sortie repoussée à un autre jour sera annoncée ce jour-là.
    let moved = [item(1, 10, "Soir", start + 44 * HOUR)];
    lock(&db).save_releases(&moved, start + 11 * HOUR).unwrap();
    assert_eq!(notice(&db, start + 12 * HOUR), None);
    let shown = notice(&db, start + 33 * HOUR).unwrap();
    assert_eq!(shown.title, "Sortie aujourd'hui à 20:00");
    assert_eq!(shown.body, "Soir, épisode 5");
}

#[test]
fn un_rappel_demande_dans_la_journee_n_annonce_pas_ce_qu_on_vient_de_voir() {
    let db = enabled();
    let start = today(&db);
    let week = [
        item(1, 10, "A", start + 20 * HOUR),
        item(2, 20, "B", start + 20 * HOUR),
    ];
    lock(&db).save_releases(&week, start).unwrap();
    remind(&db, 10);
    remind(&db, 20);
    let db10 = |at| lock(&db).skip_today(10, at, NOTIFY_FROM_HOUR).unwrap();
    // Avant l'heure de l'annonce, elle aura bien lieu.
    db10(start + 7 * HOUR);
    assert_eq!(
        lock(&db)
            .take_due_releases(start + 7 * HOUR, 0)
            .unwrap()
            .len(),
        2
    );
    lock(&db).set_agenda_enabled(false).unwrap();
    lock(&db).save_releases(&week, start).unwrap();
    db10(start + 10 * HOUR);
    assert_eq!(notice(&db, start + 10 * HOUR).unwrap().body, "B, épisode 5");
}

#[test]
fn la_notification_reste_courte_et_sur() {
    let due = |title: &str, episode| DueRelease {
        title: title.to_owned(),
        episode,
        time: "10:00".to_owned(),
    };
    assert_eq!(plan(&[]), None);
    let long = due(&"Très long titre\u{202E}\n".repeat(30), Some(1234));
    let one = plan(std::slice::from_ref(&long)).unwrap();
    assert!(one.body.ends_with("…, épisode 1234") && !one.body.contains(['\u{202E}', '\n']));
    assert!(one.body.chars().count() <= MAX_LINE_CHARS);
    let many = plan(&[
        long.clone(),
        due("Film", None),
        due("C", Some(1)),
        due("D", Some(1)),
    ]);
    let many = many.unwrap().body;
    let lines: Vec<&str> = many.lines().collect();
    assert_eq!(
        lines[1..],
        ["10:00 · Film", "10:00 · C, épisode 1", "… et 1 autre"]
    );
    let five = plan(&vec![due("X", None); 5]).unwrap();
    assert!(five.body.ends_with("… et 2 autres"));
}

#[test]
fn les_rappels_sont_bornes_et_oublies_sans_sortie() {
    let db = enabled();
    for id in 1..=MAX_REMINDERS as i64 {
        remind(&db, id);
    }
    let extra = |series_id| Reminder {
        series_id,
        title: "De plus".to_owned(),
    };
    assert!(!lock(&db).add_reminder(&extra(9999), NOW).unwrap());
    // Déjà là : accepté, sans doublon.
    assert!(lock(&db).add_reminder(&extra(1), NOW).unwrap());
    assert_eq!(lock(&db).list_reminders().unwrap().len(), MAX_REMINDERS);

    let later = NOW + FORGET_REMINDER_AFTER_SECS + 1;
    lock(&db)
        .save_releases(&[item(1, 7, "Encore là", later)], later)
        .unwrap();
    let left = lock(&db).list_reminders().unwrap();
    assert_eq!(left.iter().map(|r| r.series_id).collect::<Vec<_>>(), [7]);
}

// --- Recherche d'une série (TAY-72) -------------------------------------------------

#[tokio::test]
async fn la_recherche_rend_les_series_en_cours_sans_les_oeuvres_pour_adultes() {
    let media = |id: i64, adult: Option<bool>, romaji: &str| {
        json!({ "id": id, "episodes": 12, "isAdult": adult,
                "title": { "romaji": romaji, "english": "Frieren", "native": null },
                "coverImage": { "medium": "https://s4.anilist.co/file/c.jpg" },
                "nextAiringEpisode": { "airingAt": 1_800_000_000, "episode": 5 } })
    };
    let answer = json!({ "data": { "Page": { "media": [
        media(1, Some(false), "Sousou no Frieren"),
        media(2, Some(true), "Pour adultes"),
        media(3, None, "On ne sait pas"),
        null,
        { "id": 4, "isAdult": false, "title": { "romaji": "<b>Sans</b> date" },
          "coverImage": { "medium": "https://ailleurs.fr/c.jpg" }, "nextAiringEpisode": null },
    ] } } });
    let net = Fake::new(vec![Ok(answer)]);
    let found = search::search(&net, "frieren").await.unwrap();
    let ids: Vec<i64> = found.iter().map(|f| f.series_id).collect();
    assert_eq!(ids, [1, 4]);
    assert_eq!(found[0].title, "Sousou no Frieren");
    assert_eq!(found[0].alt_title.as_deref(), Some("Frieren"));
    assert_eq!(
        (found[0].next_airs_at, found[0].next_episode),
        (Some(1_800_000_000), Some(5))
    );
    assert!(found[0].cover.is_some());
    assert_eq!(found[1].title, "Sans date", "texte nettoyé");
    assert_eq!(found[1].cover, None, "affiche hors d'AniList ignorée");
    assert_eq!(found[1].next_airs_at, None);

    {
        let asked = net.asked.lock().unwrap();
        assert_eq!(asked.len(), 1, "une seule demande par recherche");
        assert_eq!(asked[0].1["variables"]["search"], "frieren");
        assert_eq!(asked[0].1["variables"]["perPage"], search::MAX_FOUND);
    }

    let broken = Fake::new(vec![Ok(json!({ "errors": [{ "message": "x" }] }))]);
    assert!(search::search(&broken, "frieren").await.is_err());
}

#[test]
fn une_recherche_trop_courte_ou_trop_longue_est_refusee_et_les_resultats_sont_bornes() {
    assert_eq!(search::valid_search("  one piece "), Some("one piece"));
    assert_eq!(search::valid_search(" a "), None);
    assert_eq!(
        search::valid_search(&"x".repeat(search::MAX_SEARCH_CHARS + 1)),
        None
    );

    let agenda = Agenda::default();
    let one = |id: i64| search::Found {
        series_id: id,
        title: format!("Série {id}"),
        alt_title: None,
        episodes: None,
        next_airs_at: None,
        next_episode: None,
        cover: None,
    };
    let many: Vec<_> = (1..=20).map(one).collect();
    agenda.remember_found(&many);
    assert!(agenda.found(10).is_some());
    assert!(agenda.found(11).is_none(), "au plus MAX_FOUND gardés");
    agenda.remember_found(&[one(42)]);
    assert!(agenda.found(1).is_none(), "la recherche suivante remplace");
    assert_eq!(agenda.found(42).unwrap().title, "Série 42");
}
