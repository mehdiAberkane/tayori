import { invoke } from "@tauri-apps/api/core";
import { FLAG_AFTER_FAILURES, intervalLabel } from "./settings";
import type { Source } from "./sources";

/** État d'une source, calculé côté Rust. */
export interface SourceHealth {
  sourceId: number;
  /** Date de l'article le plus récent jamais reçu (secondes Unix). */
  lastArticleAt: number | null;
  /** Articles par semaine ; `null` s'il est trop tôt pour le dire. */
  perWeek: number | null;
  /** Intervalle appliqué aujourd'hui, en minutes. */
  intervalMinutes: number;
  /** Intervalle mieux adapté au rythme de la source, s'il y en a un. */
  suggestedMinutes: number | null;
  /**
   * Articles des dernières semaines et combien ont été lus un par un (ni
   * « Tout marquer comme lu » ni une règle) ; `null` tant que les lectures ne
   * sont pas notées depuis assez longtemps.
   */
  reading: { received: number; read: number } | null;
}

/** En deçà, une source peu bavarde n'est pas dite « jamais lue ». */
export const NEVER_READ_MIN = 10;

/** Assez d'articles reçus, aucun lu : la source ne sert peut-être plus. */
export function neverRead(health: SourceHealth | undefined): boolean {
  const r = health?.reading;
  return Boolean(r && r.received >= NEVER_READ_MIN && r.read === 0);
}

/** « 3 lus sur 40 ». */
export function describeReading(
  reading: SourceHealth["reading"],
): string | null {
  if (!reading || reading.received === 0) return null;
  return `${reading.read} lu${reading.read > 1 ? "s" : ""} sur ${reading.received}`;
}

export const SILENT_CHOICES = [
  { days: 30, label: "30 jours" },
  { days: 90, label: "3 mois" },
  { days: 180, label: "6 mois" },
  { days: 365, label: "1 an" },
] as const;

export function sourcesHealth(): Promise<SourceHealth[]> {
  return invoke<SourceHealth[]>("sources_health");
}

/** Adopte la nouvelle adresse que Rust a notée pour cette source. */
export function adoptSourceAddress(id: number): Promise<Source> {
  return invoke<Source>("adopt_source_address", { id });
}

export function isFailing(source: Source): boolean {
  return source.consecutiveFailures >= FLAG_AFTER_FAILURES;
}

/** La source est en panne ou a déménagé : elle demande un geste. */
export function needsAttention(source: Source): boolean {
  return isFailing(source) || Boolean(source.movedTo);
}

/** Date depuis laquelle la source se tait, si c'est depuis au moins `days` jours. */
export function silentSince(
  source: Source,
  health: SourceHealth | undefined,
  days: number,
  nowMs: number = Date.now(),
): number | null {
  if (!health || source.lastFetchedAt === null) return null;
  const last = health.lastArticleAt ?? source.createdAt;
  return nowMs / 1000 - last >= days * 86400 ? last : null;
}

/** « toutes les 30 minutes », « une fois par jour ». */
export function describeInterval(minutes: number): string {
  if (minutes === 60) return "toutes les heures";
  if (minutes === 1440) return "une fois par jour";
  return `toutes les ${intervalLabel(minutes)}`;
}

/** Rythme en clair : « environ 3 articles par jour ». */
export function describePace(perWeek: number | null): string {
  if (perWeek === null) return "rythme pas encore connu";
  if (perWeek === 0) return "aucun article ces dernières semaines";
  const [n, unit] =
    perWeek >= 7
      ? [perWeek / 7, "jour"]
      : perWeek >= 1
        ? [perWeek, "semaine"]
        : [(perWeek * 30) / 7, "mois"];
  const count = Math.max(1, Math.round(n));
  return `environ ${count} article${count > 1 ? "s" : ""} par ${unit}`;
}
