import { invoke } from "@tauri-apps/api/core";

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
}

export interface UnreadCounts {
  total: number;
  bySource: { sourceId: number; count: number }[];
}

export interface ArticleFilter {
  /** Une source, ou toutes (`null`). */
  sourceId: number | null;
  unreadOnly: boolean;
}

export const PAGE_SIZE = 200;

/** Page suivant `after` (le dernier article déjà chargé), ou la première. */
export function listArticles(
  filter: ArticleFilter,
  after: Article | null,
  limit = PAGE_SIZE,
): Promise<Article[]> {
  return invoke<Article[]>("list_articles", {
    sourceId: filter.sourceId,
    unreadOnly: filter.unreadOnly,
    before: after ? { sortAt: after.sortAt, id: after.id } : null,
    limit,
  });
}

export function unreadCounts(): Promise<UnreadCounts> {
  return invoke<UnreadCounts>("unread_counts");
}

export function setArticleRead(id: number, read: boolean): Promise<boolean> {
  return invoke<boolean>("set_article_read", { id, read });
}

export function markAllRead(sourceId: number | null): Promise<number> {
  return invoke<number>("mark_all_read", { sourceId });
}

/** Ouvre l'article dans le navigateur du système (adresse vérifiée côté Rust) et le marque lu. */
export function openArticle(id: number): Promise<void> {
  return invoke<void>("open_article", { id });
}
