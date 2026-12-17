import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { RefreshReport } from "./sources";

export interface Settings {
  /** Intervalle d'actualisation par défaut, en minutes. */
  refreshIntervalMinutes: number;
  /** Conservation des articles lus, en jours ; 0 : pour toujours. */
  keepReadDays: number;
  /** Charger les images sans le demander ; sinon, un bouton du lecteur les charge. */
  loadImages: boolean;
  /** Se présenter aux sites sous un nom générique au lieu de « Tayori ». */
  genericUserAgent: boolean;
}

/** Événement envoyé par l'actualisation en arrière-plan. */
export type RefreshEvent =
  | { kind: "started"; sources: number }
  | { kind: "finished"; at: number; report: RefreshReport };

/** Une source est signalée après autant d'échecs d'affilée (comme côté Rust). */
export const FLAG_AFTER_FAILURES = 3;

export const INTERVAL_CHOICES = [
  { minutes: 15, label: "15 minutes" },
  { minutes: 30, label: "30 minutes" },
  { minutes: 60, label: "1 heure" },
  { minutes: 180, label: "3 heures" },
  { minutes: 360, label: "6 heures" },
  { minutes: 1440, label: "1 jour" },
] as const;

/** « 3 heures », « 45 minutes ». */
export function intervalLabel(minutes: number): string {
  return INTERVAL_CHOICES.find((c) => c.minutes === minutes)?.label ?? `${minutes} minutes`;
}

export const KEEP_READ_CHOICES = [
  { days: 7, label: "7 jours" },
  { days: 30, label: "30 jours" },
  { days: 90, label: "3 mois" },
  { days: 365, label: "1 an" },
  { days: 0, label: "Toujours" },
] as const;

export function getSettings(): Promise<Settings> {
  return invoke<Settings>("get_settings");
}

/** Taille de la base sur le disque, en octets. */
export function getDatabaseSize(): Promise<number> {
  return invoke<number>("get_database_size");
}

export function updateSettings(settings: Settings): Promise<Settings> {
  return invoke<Settings>("update_settings", { ...settings });
}

/** Intervalle propre à une source ; `null` pour suivre le réglage général. */
export function setSourceInterval(sourceId: number, minutes: number | null): Promise<boolean> {
  return invoke<boolean>("set_source_interval", { sourceId, minutes });
}

/** Signale à Rust si le PC est en ligne : rien ne part hors ligne. */
export function setOnline(online: boolean): Promise<void> {
  return invoke<void>("set_online", { online });
}

export function onRefreshEvent(handler: (event: RefreshEvent) => void): Promise<UnlistenFn> {
  return listen<RefreshEvent>("refresh", (e) => handler(e.payload));
}
