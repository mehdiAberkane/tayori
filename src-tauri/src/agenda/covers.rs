//! Affiches des séries de l'agenda (TAY-70). La fenêtre ne charge rien : elle
//! donne un numéro de série, Tayori télécharge l'affiche dont l'adresse a été
//! vérifiée à la réception (`anilist::cover_url`) et la rend en adresse `data:`,
//! seule forme d'image que la CSP accepte. Rien n'est gardé : la fenêtre garde
//! les images le temps de l'affichage.

use base64::Engine;
use tokio::sync::Semaphore;

use super::anilist::cover_url;
use crate::net::{AddressPolicy, Fetch, check_url};
use crate::reader::sniff_image;

/// Une miniature d'AniList pèse quelques dizaines de kilo-octets.
pub const MAX_COVER_BYTES: usize = 512 * 1024;
/// Affiches téléchargées à la fois.
pub const MAX_PARALLEL: usize = 4;

pub struct Covers {
    slots: Semaphore,
}

impl Default for Covers {
    fn default() -> Self {
        Self {
            slots: Semaphore::new(MAX_PARALLEL),
        }
    }
}

impl Covers {
    /// Télécharge l'affiche enregistrée `raw`, en PNG, JPEG ou WebP seulement.
    pub async fn load<F: Fetch>(&self, fetcher: &F, raw: &str) -> Result<String, String> {
        let refused = || "affiche refusée : adresse hors d'AniList".to_owned();
        let url = cover_url(raw).ok_or_else(refused)?;
        check_url(&url, AddressPolicy::default()).map_err(|e| e.to_string())?;
        let _slot = self
            .slots
            .acquire()
            .await
            .map_err(|_| "chargement des affiches arrêté".to_owned())?;
        let fetched = fetcher
            .fetch(&url, MAX_COVER_BYTES)
            .await
            .map_err(|e| format!("affiche indisponible : {e}"))?;
        // Une redirection ne mène pas ailleurs que chez AniList.
        cover_url(fetched.url.as_str()).ok_or_else(refused)?;
        let mime = sniff_image(&fetched.body)
            .filter(|m| matches!(*m, "image/png" | "image/jpeg" | "image/webp"))
            .ok_or_else(|| "affiche refusée : format non reconnu".to_owned())?;
        let data = base64::engine::general_purpose::STANDARD.encode(&fetched.body);
        Ok(format!("data:{mime};base64,{data}"))
    }
}

#[cfg(test)]
#[path = "covers_tests.rs"]
mod tests;
