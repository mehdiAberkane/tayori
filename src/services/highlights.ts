import { invoke } from "@tauri-apps/api/core";

/** Un passage surligné dans le lecteur, avec sa note (TAY-69). */
export interface Highlight {
  id: number;
  articleId: number;
  quote: string;
  /** Vide : pas de note. */
  note: string;
  createdAt: number;
}

/** Un surlignage et l'article d'où il vient. */
export interface HighlightEntry extends Highlight {
  articleTitle: string;
  articleUrl: string | null;
  sourceId: number;
}

/** Longueur d'un passage ou d'une note (vérifiée aussi côté Rust). */
export const MAX_HIGHLIGHT_CHARS = 2000;

export function addHighlight(
  articleId: number,
  quote: string,
  note: string,
): Promise<Highlight> {
  return invoke<Highlight>("add_highlight", { articleId, quote, note });
}

export function setHighlightNote(id: number, note: string): Promise<boolean> {
  return invoke<boolean>("set_highlight_note", { id, note });
}

export function deleteHighlight(id: number): Promise<boolean> {
  return invoke<boolean>("delete_highlight", { id });
}

/** Tous les surlignages, les plus récents d'abord. */
export function listHighlights(): Promise<HighlightEntry[]> {
  return invoke<HighlightEntry[]>("list_highlights");
}

/** Exporte tous les surlignages en Markdown ; `false` si annulé. */
export function exportHighlights(): Promise<boolean> {
  return invoke<boolean>("export_highlights", {
    utcOffset: -new Date().getTimezoneOffset(),
  });
}

/**
 * Découpe un texte autour des passages surlignés qu'il contient en entier :
 * `[texte, surligné ?]`, dans l'ordre. Un passage à cheval sur deux nœuds n'est
 * pas marqué dans le texte, mais reste dans la liste des surlignages.
 */
export function splitMarks(
  text: string,
  quotes: readonly string[],
): [string, boolean][] {
  const parts: [string, boolean][] = [];
  let rest = text;
  for (;;) {
    let best: { at: number; quote: string } | null = null;
    for (const quote of quotes) {
      if (!quote) continue;
      const at = rest.indexOf(quote);
      if (
        at >= 0 &&
        (!best ||
          at < best.at ||
          (at === best.at && quote.length > best.quote.length))
      ) {
        best = { at, quote };
      }
    }
    if (!best) break;
    if (best.at > 0) parts.push([rest.slice(0, best.at), false]);
    parts.push([best.quote, true]);
    rest = rest.slice(best.at + best.quote.length);
  }
  if (rest) parts.push([rest, false]);
  return parts;
}
