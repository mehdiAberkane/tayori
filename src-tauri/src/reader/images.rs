//! Chargement des images de l'article ouvert, en quantité bornée.
//!
//! Un flux choisit les adresses de ses images : les charger dit au site qui lit
//! et quand, et un article piégé pourrait en contenir des milliers. D'où :
//! - rien n'est demandé sans le réglage général ou une demande de l'utilisateur
//!   (vérifié par la commande) ;
//! - au plus `MAX_IMAGES` images par article (`sanitize`), `MAX_PARALLEL` à la
//!   fois, et `MAX_TOTAL_BYTES` par ouverture ;
//! - les adresses sont relevées une fois, à l'ouverture : charger une image ne
//!   relit ni la base ni le contenu de l'article.

use std::sync::{Mutex, MutexGuard};

use tokio::sync::Semaphore;
use url::Url;

use super::{ImageError, MAX_IMAGE_BYTES, fetch_image, pack_image};
use crate::net::{Fetch, NetError};

/// Nombre d'images chargées en même temps.
pub const MAX_PARALLEL: usize = 4;
/// Octets chargés au plus pour un article ouvert. Les chargements déjà partis
/// se terminent : le total peut dépasser de `MAX_PARALLEL` images.
pub const MAX_TOTAL_BYTES: usize = 30 * 1024 * 1024;

struct OpenArticle {
    id: i64,
    images: Vec<Url>,
    loaded_bytes: usize,
}

/// Images de l'article affiché dans le lecteur.
pub struct ArticleImages {
    current: Mutex<Option<OpenArticle>>,
    slots: Semaphore,
}

impl Default for ArticleImages {
    fn default() -> Self {
        Self {
            current: Mutex::default(),
            slots: Semaphore::new(MAX_PARALLEL),
        }
    }
}

impl ArticleImages {
    fn current(&self) -> MutexGuard<'_, Option<OpenArticle>> {
        self.current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Un article vient d'être ouvert : ses images remplacent les précédentes.
    pub fn open(&self, id: i64, images: Vec<Url>) {
        *self.current() = Some(OpenArticle {
            id,
            images,
            loaded_bytes: 0,
        });
    }

    /// L'article ouvert vient d'être chargé en entier : ses images changent. Sans
    /// effet si un autre article a été ouvert entre-temps.
    pub fn replace(&self, id: i64, images: Vec<Url>) {
        if let Some(open) = self.current().as_mut().filter(|open| open.id == id) {
            open.images = images;
        }
    }

    /// La fenêtre se ferme : plus aucune image à charger.
    pub fn close(&self) {
        *self.current() = None;
    }

    /// Charge la n-ième image de l'article ouvert, prête à partir en binaire
    /// (`pack_image`).
    pub async fn load<F: Fetch>(
        &self,
        fetcher: &F,
        article_id: i64,
        index: usize,
    ) -> Result<Vec<u8>, ImageError> {
        let _slot = self
            .slots
            .acquire()
            .await
            .map_err(|_| ImageError::NotOpen)?;
        // Relu après l'attente : l'article a pu être fermé pour un autre.
        let url = {
            let current = self.current();
            let open = current
                .as_ref()
                .filter(|open| open.id == article_id)
                .ok_or(ImageError::NotOpen)?;
            if open.loaded_bytes >= MAX_TOTAL_BYTES {
                return Err(ImageError::BudgetSpent);
            }
            open.images.get(index).cloned().ok_or(ImageError::NotOpen)?
        };
        let fetched = fetch_image(fetcher, &url).await;
        // Une réponse refusée a coûté elle aussi.
        let cost = match &fetched {
            Ok(body) => body.len(),
            Err(ImageError::Net(NetError::TooLarge { .. })) => MAX_IMAGE_BYTES,
            Err(_) => 0,
        };
        if let Some(open) = self.current().as_mut().filter(|o| o.id == article_id) {
            open.loaded_bytes = open.loaded_bytes.saturating_add(cost);
        }
        pack_image(fetched?)
    }
}
