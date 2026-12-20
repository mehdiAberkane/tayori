import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** Un épisode qui sort cette semaine. */
export interface Release {
  id: number;
  seriesId: number;
  title: string;
  /** Titre anglais, s'il est différent. */
  altTitle: string | null;
  episode: number | null;
  /** Nombre d'épisodes prévus. */
  episodes: number | null;
  airsAt: number;
  /** AniList a donné une affiche pour la série (`loadSeriesCover`). */
  hasCover: boolean;
}

export interface Reminder {
  seriesId: number;
  title: string;
}

export interface Agenda {
  /** Coupé par défaut : rien n'est demandé à AniList. */
  enabled: boolean;
  fetchedAt: number | null;
  /** Pourquoi la dernière demande a échoué. */
  error: string | null;
  releases: Release[];
  /** Séries annoncées le jour de leur sortie. */
  reminders: Reminder[];
}

/** Une série trouvée sur AniList (TAY-72). */
export interface Found {
  seriesId: number;
  title: string;
  altTitle: string | null;
  episodes: number | null;
  /** Prochain épisode annoncé, s'il y en a un. */
  nextAirsAt: number | null;
  nextEpisode: number | null;
  hasCover: boolean;
}

/** Cherche une série sur AniList (une demande par recherche). */
export function searchSeries(text: string): Promise<Found[]> {
  return invoke<Found[]>("search_series", { text });
}

/** Texte comparé sans majuscules ni accents. */
export function fold(text: string): string {
  return text.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase();
}

export function getAgenda(): Promise<Agenda> {
  return invoke<Agenda>("get_agenda");
}

export function setAgendaEnabled(enabled: boolean): Promise<Agenda> {
  return invoke<Agenda>("set_agenda_enabled", { enabled });
}

export function setReminder(seriesId: number, remind: boolean): Promise<Agenda> {
  return invoke<Agenda>("set_reminder", { seriesId, remind });
}

/**
 * Affiche d'une série de la semaine, en adresse `data:` : Tayori la télécharge
 * depuis AniList, la fenêtre ne charge rien elle-même.
 */
export function loadSeriesCover(seriesId: number): Promise<string> {
  return invoke<string>("load_series_cover", { seriesId });
}

/** Ouvre la page d'une série dans le navigateur du système. */
export function openSeries(seriesId: number): Promise<void> {
  return invoke<void>("open_series", { seriesId });
}

/** L'agenda a été mis à jour. */
export function onAgendaEvent(handler: () => void): Promise<UnlistenFn> {
  return listen("agenda", () => handler());
}
