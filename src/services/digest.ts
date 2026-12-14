import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { AiProvider } from "./summary";

/** Résumé d'une catégorie pour un jour. */
export interface Digest {
  /** Jour local, « AAAA-MM-JJ ». */
  day: string;
  /** `null` : les sources sans catégorie. */
  categoryId: number | null;
  /** Nom de la catégorie au moment du résumé. */
  category: string | null;
  writtenAt: number;
  provider: AiProvider;
  /** Texte brut : il vient d'un modèle qui a lu des articles non fiables. */
  text: string;
  /** Articles lus par le modèle, sur `unread` non lus récents. */
  articles: number;
  unread: number;
}

export interface DigestOverview {
  /** Modèle prêt à écrire ; `null` si les résumés sont coupés ou mal réglés. */
  provider: AiProvider | null;
  /** Catégories à résumer maintenant : autant de demandes au modèle. */
  topics: number;
  running: { done: number; total: number } | null;
  /** Pourquoi le dernier essai s'est arrêté. */
  error: string | null;
  digests: Digest[];
}

export function getDigests(): Promise<DigestOverview> {
  return invoke<DigestOverview>("get_digests");
}

/** Lance le résumé du jour ; la suite arrive par `onDigestEvent`. */
export function startDigest(): Promise<void> {
  return invoke<void>("start_digest");
}

export function cancelDigest(): Promise<void> {
  return invoke<void>("cancel_digest");
}

/** Le résumé du jour a avancé, ou s'est terminé. */
export function onDigestEvent(handler: () => void): Promise<UnlistenFn> {
  return listen("digest", () => handler());
}
