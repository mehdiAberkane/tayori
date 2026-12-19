import { useEffect, useState } from "react";
import { openArticle } from "../services/articles";
import {
  deleteHighlight,
  exportHighlights,
  listHighlights,
  type HighlightEntry,
} from "../services/highlights";
import { errorMessage, type Source } from "../services/sources";
import { formatDate } from "../utils/format";

interface Props {
  sources: Source[];
}

/** Tous les passages surlignés, par article, avec leurs notes (TAY-69). */
export function HighlightsView({ sources }: Props) {
  const [entries, setEntries] = useState<HighlightEntry[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [exported, setExported] = useState(false);

  useEffect(() => {
    let cancelled = false;
    listHighlights()
      .then((list) => {
        if (!cancelled) setEntries(list);
      })
      .catch((err) => {
        if (!cancelled) setError(errorMessage(err));
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const names = new Map(sources.map((s) => [s.id, s.title]));
  // Un groupe par article, dans l'ordre du plus récent surlignage.
  const groups: HighlightEntry[][] = [];
  for (const entry of entries ?? []) {
    const group = groups.find((g) => g[0].articleId === entry.articleId);
    if (group) group.push(entry);
    else groups.push([entry]);
  }

  async function remove(id: number) {
    setError(null);
    try {
      await deleteHighlight(id);
      setEntries((list) => list?.filter((e) => e.id !== id) ?? null);
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  async function exportAll() {
    setError(null);
    setExported(false);
    try {
      setExported(await exportHighlights());
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  async function openOriginal(articleId: number) {
    setError(null);
    try {
      await openArticle(articleId);
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  return (
    <section
      className="mx-auto max-w-3xl space-y-4 px-6 py-6"
      aria-label="Surlignages"
    >
      <header className="flex flex-wrap items-baseline justify-between gap-2">
        <h2 className="text-lg font-semibold">Surlignages</h2>
        {groups.length > 0 && (
          <button
            type="button"
            onClick={() => void exportAll()}
            className="text-sm text-link hover:underline"
          >
            Exporter en Markdown
          </button>
        )}
      </header>
      {exported && (
        <p role="status" className="text-xs text-muted">
          Surlignages exportés.
        </p>
      )}
      {error && (
        <p role="alert" className="text-sm text-danger">
          {error}
        </p>
      )}
      {entries === null && !error && (
        <p className="text-sm text-muted">Chargement…</p>
      )}
      {entries?.length === 0 && (
        <p className="text-sm text-muted">
          Aucun surlignage : sélectionnez un passage dans le lecteur, puis «
          Surligner ».
        </p>
      )}
      {groups.map((group) => {
        const first = group[0];
        return (
          <article
            key={first.articleId}
            className="space-y-2 rounded-md border border-line p-3"
          >
            <h3 className="font-semibold">
              {first.articleTitle || "(sans titre)"}
            </h3>
            <p className="flex flex-wrap gap-3 text-xs text-muted">
              {names.get(first.sourceId) && (
                <span>{names.get(first.sourceId)}</span>
              )}
              {first.articleUrl && (
                <button
                  type="button"
                  onClick={() => void openOriginal(first.articleId)}
                  className="text-link hover:underline"
                >
                  Ouvrir l'article d'origine
                </button>
              )}
            </p>
            <ul className="space-y-2 text-sm">
              {group.map((h) => (
                <li key={h.id} className="space-y-1">
                  <blockquote className="border-l-4 border-warn pl-2">
                    {h.quote}
                  </blockquote>
                  <p className="flex flex-wrap gap-3 text-xs">
                    {h.note && <span>{h.note}</span>}
                    <span className="text-muted">
                      {formatDate(h.createdAt)}
                    </span>
                    <button
                      type="button"
                      onClick={() => void remove(h.id)}
                      aria-label={`Effacer « ${h.quote.slice(0, 40)} »`}
                      className="text-danger hover:underline"
                    >
                      Effacer
                    </button>
                  </p>
                </li>
              ))}
            </ul>
          </article>
        );
      })}
    </section>
  );
}
