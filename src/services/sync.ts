import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/**
 * Synchronisation par un dossier partagé. Le dossier est choisi, lu et écrit par
 * Rust : la fenêtre ne voit que l'aperçu et l'état.
 */

export interface SyncComputer {
  name: string;
  writtenAt: number | null;
  error: string | null;
}

export interface SyncStatus {
  /** `null` : synchronisation arrêtée. */
  folder: string | null;
  computer: string;
  lastAt: number | null;
  lastError: string | null;
  computers: SyncComputer[];
}

export interface SyncPreview {
  folder: string;
  computers: string[];
  sourcesReceived: number;
  categoriesReceived: number;
  sourcesSent: number;
}

export function getSyncStatus(): Promise<SyncStatus> {
  return invoke<SyncStatus>("sync_status");
}

/** Choisit un dossier ; `null` si annulé. Rien n'est partagé. */
export function pickSyncFolder(): Promise<SyncPreview | null> {
  return invoke<SyncPreview | null>("pick_sync_folder");
}

/** Active la synchronisation avec le dossier de l'aperçu. */
export function confirmSync(): Promise<SyncStatus> {
  return invoke<SyncStatus>("confirm_sync");
}

export function syncNow(): Promise<SyncStatus> {
  return invoke<SyncStatus>("sync_now");
}

export function stopSync(): Promise<SyncStatus> {
  return invoke<SyncStatus>("stop_sync");
}

/** Des changements d'un autre ordinateur viennent d'arriver ; `items` : autre chose que des articles. */
export function onSynced(
  handler: (items: boolean) => void,
): Promise<UnlistenFn> {
  return listen<boolean>("synced", (event) => handler(event.payload));
}
