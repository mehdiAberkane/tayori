import { useState, type FormEvent } from "react";
import {
  addSource,
  discoverFeeds,
  errorMessage,
  type FeedPreview,
  type Source,
} from "../services/sources";
import { formatDate, hostOf } from "../utils/format";
import type { Category } from "../services/categories";

interface Props {
  onAdded: (source: Source) => void;
  /** Catégories proposées à l'ajout. */
  categories?: Category[];
}

type State =
  | { kind: "idle" }
  | { kind: "searching" }
  | { kind: "results"; previews: FeedPreview[] }
  | { kind: "error"; message: string };

/** Champ « Ajouter une source » : adresse d'un site ou d'un flux, aperçu, puis ajout. */
export function AddSource({ onAdded, categories = [] }: Props) {
  const [address, setAddress] = useState("");
  const [categoryId, setCategoryId] = useState<number | null>(null);
  const [state, setState] = useState<State>({ kind: "idle" });
  const [adding, setAdding] = useState<string | null>(null);
  const [addError, setAddError] = useState<string | null>(null);

  async function search(event: FormEvent) {
    event.preventDefault();
    if (!address.trim()) return;
    setState({ kind: "searching" });
    setAddError(null);
    try {
      const previews = await discoverFeeds(address);
      setState({ kind: "results", previews });
    } catch (err) {
      setState({ kind: "error", message: errorMessage(err) });
    }
  }

  async function add(preview: FeedPreview) {
    setAdding(preview.feedUrl);
    setAddError(null);
    try {
      const source = await addSource(preview, preview.title, categoryId);
      setAddress("");
      setState({ kind: "idle" });
      onAdded(source);
    } catch (err) {
      setAddError(errorMessage(err));
    } finally {
      setAdding(null);
    }
  }

  return (
    <section className="mx-auto w-full max-w-2xl space-y-4 p-6" aria-label="Ajouter une source">
      <h2 className="text-lg font-semibold">Ajouter une source</h2>
      <form onSubmit={search} className="flex gap-2">
        <label htmlFor="source-address" className="sr-only">
          Adresse d'un site ou d'un flux
        </label>
        <input
          id="source-address"
          type="text"
          inputMode="url"
          autoComplete="off"
          spellCheck={false}
          placeholder="exemple.fr ou https://exemple.fr/feed"
          value={address}
          onChange={(e) => setAddress(e.target.value)}
          className="flex-1 rounded-md border border-zinc-300 bg-transparent px-3 py-2 text-sm outline-none focus:border-sky-500 dark:border-zinc-700"
        />
        <button
          type="submit"
          disabled={state.kind === "searching" || !address.trim()}
          className="rounded-md bg-sky-600 px-4 py-2 text-sm font-medium text-white hover:bg-sky-500 disabled:opacity-50"
        >
          {state.kind === "searching" ? "Recherche…" : "Chercher"}
        </button>
      </form>
      {categories.length > 0 && (
        <label className="flex items-center gap-2 text-sm text-zinc-500">
          Catégorie
          <select
            value={categoryId ?? ""}
            onChange={(e) => setCategoryId(e.target.value ? Number(e.target.value) : null)}
            className="rounded border border-zinc-300 bg-transparent px-2 py-1 text-sm dark:border-zinc-700"
          >
            <option value="">Sans catégorie</option>
            {categories.map((c) => (
              <option key={c.id} value={c.id}>
                {c.name}
              </option>
            ))}
          </select>
        </label>
      )}

      {state.kind === "error" && (
        <p role="alert" className="text-sm text-red-600 dark:text-red-400">
          {state.message}
        </p>
      )}
      {addError && (
        <p role="alert" className="text-sm text-red-600 dark:text-red-400">
          {addError}
        </p>
      )}

      {state.kind === "results" && (
        <>
          {state.previews.length > 1 && (
            <p className="text-sm text-zinc-500">
              Ce site propose {state.previews.length} flux : choisissez celui à suivre.
            </p>
          )}
          <ul className="space-y-3">
            {state.previews.map((preview) => (
              <li
                key={preview.feedUrl}
                className="rounded-lg border border-zinc-200 p-4 dark:border-zinc-800"
              >
                <div className="flex items-start justify-between gap-4">
                  <div className="min-w-0">
                    <p className="font-medium">{preview.title}</p>
                    <p className="truncate text-xs text-zinc-500" title={preview.feedUrl}>
                      {preview.feedUrl}
                    </p>
                  </div>
                  <button
                    type="button"
                    onClick={() => add(preview)}
                    disabled={adding !== null}
                    aria-label={`Ajouter ${preview.title}`}
                    className="shrink-0 rounded-md border border-sky-600 px-3 py-1 text-sm text-sky-700 hover:bg-sky-50 disabled:opacity-50 dark:text-sky-300 dark:hover:bg-sky-950"
                  >
                    {adding === preview.feedUrl ? "Ajout…" : "Ajouter"}
                  </button>
                </div>
                {preview.items.length > 0 ? (
                  <ul
                    className="mt-3 space-y-1 text-sm"
                    aria-label={`Derniers articles de ${preview.title}`}
                  >
                    {preview.items.map((item, i) => (
                      <li key={i} className="flex justify-between gap-4">
                        <span className="truncate">{item.title || "(sans titre)"}</span>
                        <span className="shrink-0 text-xs text-zinc-500">
                          {formatDate(item.publishedAt)}
                        </span>
                      </li>
                    ))}
                  </ul>
                ) : (
                  <p className="mt-3 text-sm text-zinc-500">Aucun article pour l'instant.</p>
                )}
                {preview.siteUrl && (
                  <p className="mt-2 text-xs text-zinc-500">Site : {hostOf(preview.siteUrl)}</p>
                )}
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  );
}
