use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use url::Url;

use super::*;
use crate::agenda::anilist::cover_url;
use crate::net::{Fetched, NetError};

const COVER: &str = "https://s4.anilist.co/file/anilistcdn/media/anime/cover/small/bx1-a.png";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nimage";

/// Faux site d'images : rend `body` depuis `final_url` (une redirection si
/// elle diffère) et note les demandes.
struct FakeCdn {
    body: Result<Vec<u8>, NetError>,
    final_url: Option<&'static str>,
    asked: Mutex<Vec<(String, usize)>>,
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
}

impl FakeCdn {
    fn new(body: &[u8]) -> Self {
        Self {
            body: Ok(body.to_vec()),
            final_url: None,
            asked: Mutex::new(Vec::new()),
            in_flight: AtomicUsize::new(0),
            max_in_flight: AtomicUsize::new(0),
        }
    }

    fn asked(&self) -> Vec<(String, usize)> {
        self.asked.lock().unwrap().clone()
    }
}

impl Fetch for FakeCdn {
    async fn fetch(&self, url: &Url, max_bytes: usize) -> Result<Fetched, NetError> {
        self.asked
            .lock()
            .unwrap()
            .push((url.to_string(), max_bytes));
        let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_in_flight.fetch_max(now, Ordering::SeqCst);
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        Ok(Fetched {
            url: self
                .final_url
                .map_or_else(|| url.clone(), |u| Url::parse(u).unwrap()),
            content_type: Some("image/png".into()),
            body: self.body.clone()?,
            validators: Default::default(),
            moved_to: None,
        })
    }
}

#[test]
fn seules_les_affiches_du_site_d_images_d_anilist_sont_gardees() {
    assert!(cover_url(COVER).is_some());
    for raw in [
        "http://s4.anilist.co/file/a.png",
        "https://s4.anilist.co.exemple.fr/a.png",
        "https://exemple.fr/s4.anilist.co/a.png",
        "https://anilist.co/file/a.png",
        "https://s4.anilist.co:8443/file/a.png",
        "https://moi:secret@s4.anilist.co/file/a.png",
        "javascript:alert(1)",
        "data:image/png;base64,AAAA",
        "/file/a.png",
        "",
    ] {
        assert!(cover_url(raw).is_none(), "{raw}");
    }
    let long = format!("{COVER}?{}", "a".repeat(600));
    assert!(cover_url(&long).is_none());
}

#[tokio::test]
async fn une_affiche_est_rendue_en_adresse_data_avec_une_taille_bornee() {
    let cdn = FakeCdn::new(PNG);
    let data = Covers::default().load(&cdn, COVER).await.unwrap();
    assert_eq!(data, "data:image/png;base64,iVBORw0KGgppbWFnZQ==");
    assert_eq!(cdn.asked(), [(COVER.to_owned(), MAX_COVER_BYTES)]);

    let jpeg = FakeCdn::new(b"\xFF\xD8\xFFjpeg");
    let data = Covers::default().load(&jpeg, COVER).await.unwrap();
    assert!(data.starts_with("data:image/jpeg;base64,"));
}

#[tokio::test]
async fn ce_qui_n_est_pas_png_jpeg_ou_webp_est_refuse() {
    for body in [&b"<svg onload=alert(1)>"[..], b"GIF89a....", b"<html>", b""] {
        let err = Covers::default()
            .load(&FakeCdn::new(body), COVER)
            .await
            .unwrap_err();
        assert_eq!(err, "affiche refusée : format non reconnu");
    }
}

#[tokio::test]
async fn une_adresse_hors_d_anilist_n_est_pas_demandee() {
    let cdn = FakeCdn::new(PNG);
    let err = Covers::default()
        .load(&cdn, "https://exemple.fr/a.png")
        .await
        .unwrap_err();
    assert_eq!(err, "affiche refusée : adresse hors d'AniList");
    assert!(cdn.asked().is_empty());
}

#[tokio::test]
async fn une_redirection_hors_d_anilist_est_refusee() {
    let mut cdn = FakeCdn::new(PNG);
    cdn.final_url = Some("https://exemple.fr/a.png");
    let err = Covers::default().load(&cdn, COVER).await.unwrap_err();
    assert_eq!(err, "affiche refusée : adresse hors d'AniList");
}

#[tokio::test]
async fn une_panne_est_dite_et_les_affiches_vont_quatre_par_quatre() {
    let mut down = FakeCdn::new(PNG);
    down.body = Err(NetError::TooLarge {
        max_bytes: MAX_COVER_BYTES,
    });
    let err = Covers::default().load(&down, COVER).await.unwrap_err();
    assert!(err.starts_with("affiche indisponible : "), "{err}");

    let cdn = FakeCdn::new(PNG);
    let covers = Covers::default();
    let loads = (0..12).map(|_| covers.load(&cdn, COVER));
    let done = futures_util::future::join_all(loads).await;
    assert!(done.iter().all(Result::is_ok));
    assert_eq!(cdn.max_in_flight.load(Ordering::SeqCst), MAX_PARALLEL);
}
