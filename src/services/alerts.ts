import { invoke } from "@tauri-apps/api/core";

/** « watch » : mis en avant ; « mute » : replié. */
export type KeywordMode = "watch" | "mute";

export interface Keyword {
  id: number;
  word: string;
  mode: KeywordMode;
  /** Le mot-clé ne doit être ni précédé ni suivi d'une lettre ou d'un chiffre. */
  wholeWord: boolean;
  /** Un nouvel article qui le contient déclenche une notification. */
  notify: boolean;
}

export function listKeywords(): Promise<Keyword[]> {
  return invoke<Keyword[]>("list_keywords");
}

/** Ajoute un mot-clé ; renvoie la liste à jour. */
export function addKeyword(
  word: string,
  mode: KeywordMode,
  wholeWord: boolean,
  notify: boolean,
): Promise<Keyword[]> {
  return invoke<Keyword[]>("add_keyword", { word, mode, wholeWord, notify });
}

export function deleteKeyword(id: number): Promise<Keyword[]> {
  return invoke<Keyword[]>("delete_keyword", { id });
}

/** Notifications des nouveaux articles d'une source (coupées par défaut). */
export function setSourceNotify(id: number, notify: boolean): Promise<boolean> {
  return invoke<boolean>("set_source_notify", { id, notify });
}

/** Notifications des nouveaux articles des sources d'une catégorie. */
export function setCategoryNotify(id: number, notify: boolean): Promise<boolean> {
  return invoke<boolean>("set_category_notify", { id, notify });
}

export function getAutostart(): Promise<boolean> {
  return invoke<boolean>("get_autostart");
}

/** Lance (ou non) Tayori au démarrage de Windows ; renvoie l'état obtenu. */
export function setAutostart(enabled: boolean): Promise<boolean> {
  return invoke<boolean>("set_autostart", { enabled });
}
