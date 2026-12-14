import { useCallback, useEffect, useRef, useState } from "react";
import type { Scope } from "../services/articles";
import type { Category } from "../services/categories";
import {
  cancelDigest,
  getDigests,
  onDigestEvent,
  startDigest,
  type Digest,
  type DigestOverview,
} from "../services/digest";
import { errorMessage } from "../services/sources";
import { formatDay, formatRelative } from "../utils/format";

interface Props {
  categories: Category[];
  onOpenCategory: (scope: Scope) => void;
  onOpenSettings: () => void;
}

/** Vue « Résumé du jour » : un texte par catégorie, et ceux des jours d'avant. */
export function DigestView({ categories, onOpenCategory, onOpenSettings }: Props) {
  const [overview, setOverview] = useState<DigestOverview | null>(null);
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const asked = useRef(0);
  const load = useCallback(async () => {
    // Les réponses peuvent arriver dans le désordre : seule la dernière compte.
    const id = ++asked.current;
    try {
      const result = await getDigests();
      if (id === asked.current) setOverview(result);
    } catch (err) {
      if (id === asked.current) setError(errorMessage(err));
    }
  }, []);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    void load();
    onDigestEvent(() => void load())
      .then((stop) => {
        if (cancelled) stop();
        else unlisten = stop;
        // Ce qui a pu avancer avant que l'écoute soit en place.
        if (!cancelled) void load();
      })
      .catch(() => {
        // Sans événements, l'état se met à jour en revenant sur cette vue.
      });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [load]);

  async function run(action: () => Promise<void>) {
    setError(null);
    setStarting(true);
    try {
      await action();
      await load();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setStarting(false);
    }
  }

  function section(digest: Digest) {
    // Une catégorie supprimée ou renommée depuis n'est plus celle du résumé.
    const reachable =
      digest.categoryId === null ||
      categories.some((c) => c.id === digest.categoryId && c.name === digest.category);
    const name = digest.category ?? "Sans catégorie";
    return (
      <section
        key={digest.categoryId ?? 0}
        aria-label={name}
        className="space-y-2 rounded-md border border-zinc-200 p-4 dark:border-zinc-800"
      >
        <div className="flex items-baseline justify-between gap-4">
          <h4 className="min-w-0 truncate text-sm font-semibold">{name}</h4>
          {reachable && (
            <button
              type="button"
              onClick={() => onOpenCategory({ kind: "category", id: digest.categoryId })}
              aria-label={`Voir les articles de ${name}`}
              className="shrink-0 text-xs text-sky-600 hover:underline"
            >
              Voir les articles
            </button>
          )}
        </div>
        <p className="whitespace-pre-wrap break-words text-sm">{digest.text}</p>
        <p className="text-xs text-zinc-500">
          {digest.articles < digest.unread
            ? `${digest.articles} articles lus sur ${digest.unread} non lus`
            : digest.articles > 1
              ? `${digest.articles} articles lus`
              : "1 article lu"}
          {digest.provider === "claude" ? ", par Claude, " : ", par un modèle local, "}
          {formatRelative(digest.writtenAt)}.
        </p>
      </section>
    );
  }

  const running = overview?.running ?? null;
  const provider = overview?.provider ?? null;
  const topics = overview?.topics ?? 0;
  const days = [...new Set(overview?.digests.map((d) => d.day))];
  const shown = error ?? (running ? null : overview?.error);

  return (
    <div className="mx-auto max-w-3xl space-y-4 p-6">
      <h2 className="text-lg font-semibold">Résumé du jour</h2>
      {overview && !provider && !running && (
        <p className="text-sm text-zinc-500">
          Choisissez d'abord qui écrit les résumés : Ollama sur ce PC, ou Claude avec votre clé.{" "}
          <button
            type="button"
            onClick={onOpenSettings}
            className="text-sky-600 hover:underline"
          >
            Ouvrir les réglages
          </button>
        </p>
      )}
      {overview && (provider || running) && (
        <div className="space-y-2">
          <button
            type="button"
            disabled={starting || (!running && topics === 0)}
            onClick={() => void run(running ? cancelDigest : startDigest)}
            className="rounded-md bg-sky-600 px-3 py-1.5 text-sm text-white disabled:opacity-50"
          >
            {running ? "Arrêter" : "Résumer la journée"}
          </button>
          {!running && (
            <p className="text-xs text-zinc-500">
              {topics === 0
                ? "Aucun article non lu dans les dernières 24 heures."
                : "Les 20 articles non lus les plus récents de chaque catégorie, sur les dernières 24 heures. Un résumé déjà fait aujourd'hui est remplacé. "}
              {topics > 0 &&
                (provider === "claude"
                  ? `Le titre et le début de ces articles partent chez Anthropic, avec votre clé : ${
                      topics > 1 ? `${topics} demandes payantes` : "1 demande payante"
                    }.`
                  : "Écrit par Ollama : rien ne sort de ce PC.")}
            </p>
          )}
        </div>
      )}
      <p role="status" className="text-sm text-zinc-500">
        {running
          ? running.total > 0
            ? `Résumé en cours : catégorie ${running.done + 1} sur ${running.total}…`
            : "Résumé en cours…"
          : ""}
      </p>
      {shown && (
        <p role="alert" className="text-sm text-red-600 dark:text-red-400">
          {shown}
        </p>
      )}
      {days.length > 0 && (
        <p className="text-xs text-zinc-500">
          Écrit par un modèle, qui peut se tromper. Un article malveillant peut aussi lui faire
          dire du faux sur un autre : ouvrez l'article avant de vous y fier. Les résumés sont
          gardés 7 jours.
        </p>
      )}
      {days.map((day, index) => (
        <details key={day} open={index === 0}>
          <summary className="cursor-pointer text-sm font-medium">{formatDay(day)}</summary>
          <div className="space-y-3 pt-3">
            {overview?.digests.filter((d) => d.day === day).map(section)}
          </div>
        </details>
      ))}
    </div>
  );
}
