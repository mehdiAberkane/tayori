//! Sorties d'épisodes d'animes, données par AniList : <https://docs.anilist.co>.
//!
//! Ses conditions interdisent d'amasser ses données et d'en faire un service de suivi
//! concurrent : on ne demande que la semaine affichée, sans compte, quelques fois par
//! jour, et chaque sortie renvoie vers sa page. Tout ce qui est propre à AniList est ici.

use serde::Deserialize;
use serde_json::json;
use url::Url;

use crate::db::Release;
use crate::feeds::clean_text_max;
use crate::net::{NetError, PostJson};

pub(super) const API: &str = "https://graphql.anilist.co/";
const PER_PAGE: u32 = 50;
/// Une semaine tient en trois pages ; la limite de débit est de 30 demandes par minute.
pub(super) const MAX_PAGES: u32 = 6;
const MAX_BYTES: usize = 512 * 1024;
pub(super) const MAX_TITLE_CHARS: usize = 200;

const QUERY: &str = "query ($page: Int, $perPage: Int, $from: Int, $to: Int) {
  Page(page: $page, perPage: $perPage) {
    pageInfo { hasNextPage }
    airingSchedules(airingAt_greater: $from, airingAt_lesser: $to, sort: TIME) {
      id episode airingAt
      media { id episodes isAdult title { romaji english native } coverImage { medium } }
    }
  }
}";

#[derive(Deserialize)]
struct Answer {
    data: Option<Data>,
}

#[derive(Deserialize)]
struct Data {
    #[serde(rename = "Page")]
    page: Option<Page>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    page_info: PageInfo,
    airing_schedules: Vec<Option<Schedule>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Schedule {
    id: i64,
    episode: Option<u32>,
    airing_at: i64,
    media: Option<Media>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Media {
    id: i64,
    episodes: Option<u32>,
    is_adult: Option<bool>,
    title: Option<Title>,
    cover_image: Option<CoverImage>,
}

#[derive(Deserialize)]
struct CoverImage {
    medium: Option<String>,
}

#[derive(Deserialize)]
struct Title {
    romaji: Option<String>,
    english: Option<String>,
    native: Option<String>,
}

/// Seul hôte d'où une affiche est chargée.
const COVER_HOST: &str = "s4.anilist.co";
const MAX_COVER_URL_BYTES: usize = 512;

/// Adresse d'affiche acceptée : https, sur le site d'images d'AniList, sans
/// port ni identifiants. Toute autre adresse reçue est ignorée.
pub fn cover_url(raw: &str) -> Option<Url> {
    if raw.len() > MAX_COVER_URL_BYTES {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    let plain = url.scheme() == "https"
        && url.host_str() == Some(COVER_HOST)
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none();
    plain.then_some(url)
}

/// Page d'un anime, faite d'un numéro : aucune adresse reçue n'est ouverte.
pub fn series_url(series_id: i64) -> String {
    format!("https://anilist.co/anime/{series_id}")
}

fn release(schedule: Schedule, from: i64, to: i64) -> Option<Release> {
    let media = schedule.media?;
    // Une œuvre dont on ne sait pas si elle est réservée aux adultes est écartée.
    if media.is_adult != Some(false) || media.id <= 0 || schedule.id <= 0 {
        return None;
    }
    if !(from..to).contains(&schedule.airing_at) {
        return None;
    }
    let titles = media.title?;
    let clean = |t: Option<String>| {
        t.map(|t| clean_text_max(&t, MAX_TITLE_CHARS))
            .filter(|t| !t.is_empty())
    };
    let english = clean(titles.english);
    let title = clean(titles.romaji)
        .or_else(|| english.clone())
        .or_else(|| clean(titles.native))?;
    Some(Release {
        id: schedule.id,
        series_id: media.id,
        alt_title: english.filter(|e| e.to_lowercase() != title.to_lowercase()),
        title,
        episode: schedule.episode,
        episodes: media.episodes,
        airs_at: schedule.airing_at,
        cover: media
            .cover_image
            .and_then(|c| c.medium)
            .and_then(|raw| cover_url(&raw))
            .map(String::from),
    })
}

/// Sorties de `from` (compris) à `to` (exclu), dans l'ordre.
pub async fn releases<N: PostJson>(net: &N, from: i64, to: i64) -> Result<Vec<Release>, NetError> {
    let unreadable = || NetError::Network("réponse d'AniList illisible".to_owned());
    let url = Url::parse(API).map_err(|_| NetError::InvalidUrl)?;
    let mut found = Vec::new();
    for page in 1..=MAX_PAGES {
        let body = json!({
            "query": QUERY,
            "variables": { "page": page, "perPage": PER_PAGE, "from": from - 1, "to": to },
        });
        let answer = net.post_json(&url, &body, MAX_BYTES).await?;
        // Une erreur GraphQL peut venir avec un statut 200 : `data` est alors vide.
        let page = serde_json::from_slice::<Answer>(&answer)
            .ok()
            .and_then(|a| a.data?.page)
            .ok_or_else(unreadable)?;
        found.extend(
            page.airing_schedules
                .into_iter()
                .flatten()
                .take(PER_PAGE as usize)
                .filter_map(|s| release(s, from, to)),
        );
        if page.page_info.has_next_page != Some(true) {
            break;
        }
    }
    Ok(found)
}
