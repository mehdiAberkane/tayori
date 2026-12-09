import { invoke } from "@tauri-apps/api/core";

/** Version trouvée. Les notes sont du texte brut, à afficher comme du texte. */
export interface UpdateInfo {
  version: string;
  currentVersion: string;
  notes: string;
}

/** Cherche une nouvelle version (côté Rust, adresse fixe en HTTPS) ; `null` si à jour. */
export function checkUpdate(): Promise<UpdateInfo | null> {
  return invoke<UpdateInfo | null>("check_update");
}

/** Télécharge, vérifie la signature, installe puis relance l'application. */
export function installUpdate(): Promise<void> {
  return invoke<void>("install_update");
}
