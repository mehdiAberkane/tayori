import { invoke } from "@tauri-apps/api/core";
import type { Severity } from "./vulns";

/** Article tel que renvoyé par Rust. Titre et résumé sont du texte brut. */
export interface Article {
  id: number;
  sourceId: number;
  guid: string | null;
  url: string | null;
  title: string;
  summary: string | null;
  author: string | null;
  /** Secondes Unix. */
  publishedAt: number | null;
  receivedAt: number;
  isRead: boolean;
  isKept: boolean;
  /** Date de classement : avec `id`, curseur de la page suivante. */
  sortAt: number;
  /** Sévérité et scores donnés par une base de vulnérabilités. */
  severity?: Severity | null;
  /** Score CVSS, de 0 à 10. */
  cvss?: number | null;
  /** Probabilité d'exploitation (EPSS), de 0 à 1. */
  epss?: number | null;
  /** L'article cite une faille dont l'exploitation est constatée (catalogue KEV). */
  exploited?: boolean;
  /** Produits surveillés touchés par cet avis. */
  products?: string[];
  /** Groupe de doublons : la même annonce, vue par plusieurs sources. */
  groupId?: number | null;
  /** Nombre de sources qui en parlent (1 : celle de l'article). */
  sources?: number;
  /** Adresse nettoyée : le lire lit aussi les doublons qui ont la même. */
  urlKey?: string | null;
  /** Mots-clés suivis trouvés dans l'article : il est mis en avant. */
  watched?: string[];
  /** Mot-clé masqué trouvé : l'article est replié. */
  mutedBy?: string | null;
  /** Suivi d'un avis qui touche un produit surveillé ; `null` : à traiter. */
  triage?: Triage | null;
  /** Le flux donne une image : la carte peut la montrer. */
  hasImage?: boolean;
}

export interface UnreadCounts {
  total: number;
  bySource: { sourceId: number; count: number }[];
  /** Articles gardés « à lire plus tard ». */
  kept: number;
}

/** Périmètre du fil. Une catégorie `null` : les sources sans catégorie. */
export type Scope =
  | { kind: "all" }
  | { kind: "source"; id: number }
  | { kind: "category"; id: number | null }
  | { kind: "kept" };

export interface ArticleFilter {
  scope: Scope;
  unreadOnly: boolean;
  /** Texte cherché (titre, résumé, contenu) ; vide : pas de recherche. */
  search?: string;
  /** Articles à partir de cette date (secondes Unix). */
  since?: number | null;
  /** Seulement les articles qui citent une faille exploitée. */
  exploitedOnly?: boolean;
  /** Seulement les articles qui touchent un produit surveillé. */
  productsOnly?: boolean;
  /** Seulement ceux-là, et encore à traiter. */
  pendingOnly?: boolean;
}

/** Où en est un avis qui touche un produit surveillé (TAY-68). */
export type Triage = "fixed" | "not_affected";

export const TRIAGE_LABELS: Record<Triage, string> = {
  fixed: "Corrigé",
  not_affected: "Non concerné",
};

/** Note où en est un avis ; `null` : de nouveau à traiter. */
export function setArticleTriage(id: number, triage: Triage | null): Promise<boolean> {
  return invoke<boolean>("set_article_triage", { id, triage });
}

export const PAGE_SIZE = 200;

/** Page suivant `after` (le dernier article déjà chargé), ou la première. */
export function listArticles(
  filter: ArticleFilter,
  after: Article | null,
  limit = PAGE_SIZE,
): Promise<Article[]> {
  return invoke<Article[]>("list_articles", {
    scope: filter.scope,
    unreadOnly: filter.unreadOnly,
    before: after ? { sortAt: after.sortAt, id: after.id } : null,
    limit,
    search: filter.search?.trim() ? filter.search : null,
    since: filter.since ?? null,
    exploitedOnly: filter.exploitedOnly ?? false,
    productsOnly: filter.productsOnly ?? false,
    pendingOnly: filter.pendingOnly ?? false,
  });
}

/** Les autres articles du même groupe, du plus récent au plus ancien. */
export function listArticleTwins(id: number): Promise<Article[]> {
  return invoke<Article[]>("list_article_twins", { id });
}

export function unreadCounts(): Promise<UnreadCounts> {
  return invoke<UnreadCounts>("unread_counts");
}

/** Marque l'article lu, et avec lui ses doublons ; ou non lu, lui seul. */
export function setArticleRead(id: number, read: boolean): Promise<boolean> {
  return invoke<boolean>("set_article_read", { id, read });
}

/** Garde l'article « à lire plus tard » (jamais nettoyé), ou le retire. */
export function setArticleKept(id: number, kept: boolean): Promise<boolean> {
  return invoke<boolean>("set_article_kept", { id, kept });
}

/**
 * Marque comme lus les articles qui correspondent au filtre affiché : périmètre,
 * recherche, période et failles exploitées (« non lus seulement » ne change rien ici).
 */
export function markAllRead(filter: ArticleFilter): Promise<number> {
  return invoke<number>("mark_all_read", {
    scope: filter.scope,
    search: filter.search?.trim() ? filter.search : null,
    since: filter.since ?? null,
    exploitedOnly: filter.exploitedOnly ?? false,
    productsOnly: filter.productsOnly ?? false,
    pendingOnly: filter.pendingOnly ?? false,
  });
}

/** Ouvre l'article dans le navigateur du système (adresse vérifiée côté Rust) et le marque lu. */
export function openArticle(id: number): Promise<void> {
  return invoke<void>("open_article", { id });
}
