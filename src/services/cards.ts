import { invoke } from "@tauri-apps/api/core";
import { imageBlob } from "./reader";

/** Le fil s'affiche en cartes (TAY-73). */
export function feedCards(): Promise<boolean> {
  return invoke<boolean>("feed_cards");
}

/** Choisir les cartes vaut accord pour charger les vignettes. */
export function setFeedCards(cards: boolean): Promise<void> {
  return invoke<void>("set_feed_cards", { cards });
}

/** Vignettes déjà reçues, gardées pour revenir en arrière sans les redemander. */
const MAX_CACHED = 60;
const cache = new Map<number, Blob>();

/** Oublie les vignettes gardées (tests). */
export function clearThumbnails() {
  cache.clear();
}

/**
 * Vignette d'un article, chargée et vérifiée par Rust, en binaire ; `null` si
 * ce n'est pas une image reconnue.
 */
export async function loadThumbnail(id: number): Promise<Blob | null> {
  const cached = cache.get(id);
  if (cached) {
    // Le plus récent passe à la fin : le plus ancien part en premier.
    cache.delete(id);
    cache.set(id, cached);
    return cached;
  }
  const data = await invoke<ArrayBuffer>("load_article_thumbnail", { id });
  const blob = data instanceof ArrayBuffer ? imageBlob(data) : null;
  if (blob) {
    cache.set(id, blob);
    if (cache.size > MAX_CACHED) cache.delete(cache.keys().next().value!);
  }
  return blob;
}
