import { invoke } from "@tauri-apps/api/core";
import type { ArticleFilter } from "./articles";

/**
 * Export en Markdown. Rust écrit le texte et ouvre la fenêtre « Enregistrer » :
 * la fenêtre ne donne que les filtres affichés, ou le numéro de l'article.
 */

export interface ExportReport {
  /** Articles écrits dans le fichier. */
  articles: number;
  /** Il y en avait plus que la limite : les plus anciens n'y sont pas. */
  truncated: boolean;
}

/** Décalage horaire de ce PC, en minutes à l'est de Greenwich. */
const utcOffset = () => -new Date().getTimezoneOffset();

/** Exporte les articles qui correspondent au filtre ; `null` si annulé. */
export function exportArticles(filter: ArticleFilter): Promise<ExportReport | null> {
  return invoke<ExportReport | null>("export_articles", {
    filter: {
      scope: filter.scope,
      unreadOnly: filter.unreadOnly,
      search: filter.search?.trim() ? filter.search : null,
      since: filter.since ?? null,
      exploitedOnly: filter.exploitedOnly ?? false,
      productsOnly: filter.productsOnly ?? false,
      pendingOnly: filter.pendingOnly ?? false,
    },
    utcOffset: utcOffset(),
  });
}

/** Exporte un article et son contenu ; `false` si annulé. */
export function exportArticle(id: number): Promise<boolean> {
  return invoke<boolean>("export_article", { id, utcOffset: utcOffset() });
}
