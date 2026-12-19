import { invoke } from "@tauri-apps/api/core";
import type { Scope } from "./articles";

/** Une recherche enregistrée et ses non-lus (TAY-66). */
export interface SavedSearch {
  id: number;
  name: string;
  search: string;
  scope: Scope;
  exploitedOnly: boolean;
  productsOnly: boolean;
  unread: number;
}

/** Ce qu'une recherche enregistrée remet dans le fil. */
export interface SearchPreset {
  search: string;
  exploitedOnly: boolean;
  productsOnly: boolean;
  /** Change à chaque ouverture : rouvrir la même recherche la réapplique. */
  nonce: number;
}

export const MAX_SAVED_NAME_CHARS = 80;

export function savedSearches(): Promise<SavedSearch[]> {
  return invoke<SavedSearch[]>("saved_searches");
}

export function saveSearch(
  name: string,
  scope: Scope,
  search: string,
  exploitedOnly: boolean,
  productsOnly: boolean,
): Promise<SavedSearch> {
  return invoke<SavedSearch>("save_search", {
    name,
    scope,
    search: search.trim() || null,
    exploitedOnly,
    productsOnly,
  });
}

export function deleteSavedSearch(id: number): Promise<boolean> {
  return invoke<boolean>("delete_saved_search", { id });
}
