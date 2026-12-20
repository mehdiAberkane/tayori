//! Recherche d'une série sur AniList, pour la suivre (TAY-72).
//!
//! Une demande par recherche lancée par l'utilisateur (jamais à la frappe), les
//! séries en cours ou annoncées seulement, sans les œuvres pour adultes. Les
//! résultats ne sont gardés qu'en mémoire, le temps de choisir un rappel.

use serde::{Serialize, Serializer};
use serde_json::json;
use url::Url;

use super::anilist::{API, MAX_TITLE_CHARS, cover_url};
use crate::feeds::clean_text_max;
use crate::net::{NetError, PostJson};

/// Résultats demandés, et gardés.
pub const MAX_FOUND: usize = 10;
/// Longueur d'une recherche, en caractères.
pub const MIN_SEARCH_CHARS: usize = 2;
pub const MAX_SEARCH_CHARS: usize = 100;
const MAX_BYTES: usize = 256 * 1024;

const QUERY: &str = "query ($search: String, $perPage: Int) {
  Page(page: 1, perPage: $perPage) {
    media(search: $search, type: ANIME, isAdult: false, sort: SEARCH_MATCH,
          status_in: [RELEASING, NOT_YET_RELEASED]) {
      id episodes isAdult title { romaji english native } coverImage { medium }
      nextAiringEpisode { airingAt episode }
    }
  }
}";

fn exists<S: Serializer>(value: &Option<String>, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_bool(value.is_some())
}

/// Une série trouvée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub series_id: i64,
    pub title: String,
    pub alt_title: Option<String>,
    pub episodes: Option<u32>,
    /// Prochain épisode annoncé, s'il y en a un.
    pub next_airs_at: Option<i64>,
    pub next_episode: Option<u32>,
    /// Adresse d'affiche vérifiée ; la fenêtre ne sait que si elle existe.
    #[serde(rename = "hasCover", serialize_with = "exists")]
    pub cover: Option<String>,
}

#[derive(serde::Deserialize)]
struct Answer {
    data: Option<Data>,
}

#[derive(serde::Deserialize)]
struct Data {
    #[serde(rename = "Page")]
    page: Option<Page>,
}

#[derive(serde::Deserialize)]
struct Page {
    media: Vec<Option<Media>>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Media {
    id: i64,
    episodes: Option<u32>,
    is_adult: Option<bool>,
    title: Option<Title>,
    cover_image: Option<Cover>,
    next_airing_episode: Option<Next>,
}

#[derive(serde::Deserialize)]
struct Title {
    romaji: Option<String>,
    english: Option<String>,
    native: Option<String>,
}

#[derive(serde::Deserialize)]
struct Cover {
    medium: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Next {
    airing_at: Option<i64>,
    episode: Option<u32>,
}

fn found(media: Media) -> Option<Found> {
    if media.is_adult != Some(false) || media.id <= 0 {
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
    let next = media.next_airing_episode;
    Some(Found {
        series_id: media.id,
        alt_title: english.filter(|e| e.to_lowercase() != title.to_lowercase()),
        title,
        episodes: media.episodes,
        next_airs_at: next.as_ref().and_then(|n| n.airing_at).filter(|t| *t > 0),
        next_episode: next.and_then(|n| n.episode),
        cover: media
            .cover_image
            .and_then(|c| c.medium)
            .and_then(|raw| cover_url(&raw))
            .map(String::from),
    })
}

/// Texte cherché, sans les blancs autour ; `None` s'il est trop court ou trop long.
pub fn valid_search(text: &str) -> Option<&str> {
    let text = text.trim();
    let n = text.chars().count();
    (MIN_SEARCH_CHARS..=MAX_SEARCH_CHARS)
        .contains(&n)
        .then_some(text)
}

/// Séries d'AniList qui correspondent au texte (déjà validé).
pub async fn search<N: PostJson>(net: &N, text: &str) -> Result<Vec<Found>, NetError> {
    let url = Url::parse(API).map_err(|_| NetError::InvalidUrl)?;
    let body = json!({ "query": QUERY, "variables": { "search": text, "perPage": MAX_FOUND } });
    let answer = net.post_json(&url, &body, MAX_BYTES).await?;
    let page = serde_json::from_slice::<Answer>(&answer)
        .ok()
        .and_then(|a| a.data?.page)
        .ok_or_else(|| NetError::Network("réponse d'AniList illisible".to_owned()))?;
    Ok(page
        .media
        .into_iter()
        .flatten()
        .take(MAX_FOUND)
        .filter_map(found)
        .collect())
}
