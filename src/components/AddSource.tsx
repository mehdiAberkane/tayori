import { useState, type FormEvent } from "react";
import {
  addPage,
  addSource,
  discoverFeeds,
  errorMessage,
  previewPage,
  type FeedPreview,
  type PagePreview,
  type Source,
} from "../services/sources";
import { formatDate, hostOf, INSECURE_NOTE, isInsecure } from "../utils/format";
import type { Category } from "../services/categories";
import { addVulnSource } from "../services/vulns";
import { AddVulnSource } from "./AddVulnSource";

interface Props {
  onAdded: (source: Source) => void;
  /** Catégories proposées à l'ajout. */
  categories?: Category[];
}

type Mode = "feed" | "page" | "vuln";

type State =
  | { kind: "idle" }
  | { kind: "searching" }
  | { kind: "results"; previews: FeedPreview[] }
  | { kind: "page"; preview: PagePreview; selector: string }
  | { kind: "error"; message: string };

const inputClass =
  "rounded-md border border-field bg-panel px-3 py-2 text-sm outline-none focus:border-accent";
const primaryButton =
  "rounded-md bg-accent px-4 py-2 text-sm font-medium text-on-accent hover:opacity-90 disabled:opacity-50";
const addButton =
  "shrink-0 rounded-md border border-accent px-3 py-1 text-sm text-link hover:bg-hover disabled:opacity-50";

/**
 * « Ajouter une source » : un flux (adresse d'un site, d'un flux, d'une chaîne
 * YouTube, d'un compte Mastodon ou Bluesky, d'un dépôt), une page web suivie avec un sélecteur CSS, ou une base de
 * vulnérabilités. Aperçu puis ajout, sauf pour une base : il n'y a qu'à choisir.
 */
export function AddSource({ onAdded, categories = [] }: Props) {
  const [mode, setMode] = useState<Mode>("feed");
  const [address, setAddress] = useState("");
  const [pageAddress, setPageAddress] = useState("");
  const [selector, setSelector] = useState("");
  const [categoryId, setCategoryId] = useState<number | null>(null);
  const [state, setState] = useState<State>({ kind: "idle" });
  const [adding, setAdding] = useState<string | null>(null);
  const [addError, setAddError] = useState<string | null>(null);

  function switchMode(next: Mode) {
    setMode(next);
    setState({ kind: "idle" });
    setAddError(null);
  }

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

  async function previewWatchedPage(event: FormEvent) {
    event.preventDefault();
    if (!pageAddress.trim() || !selector.trim()) return;
    setState({ kind: "searching" });
    setAddError(null);
    const chosen = selector.trim();
    try {
      const preview = await previewPage(pageAddress, chosen);
      setState({ kind: "page", preview, selector: chosen });
    } catch (err) {
      setState({ kind: "error", message: errorMessage(err) });
    }
  }

  async function finish(key: string, add: () => Promise<Source>) {
    setAdding(key);
    setAddError(null);
    try {
      const source = await add();
      setAddress("");
      setPageAddress("");
      setSelector("");
      setState({ kind: "idle" });
      onAdded(source);
    } catch (err) {
      setAddError(errorMessage(err));
    } finally {
      setAdding(null);
    }
  }

  const tab = (value: Mode, label: string) => (
    <button
      type="button"
      aria-pressed={mode === value}
      onClick={() => switchMode(value)}
      className={`rounded-md px-3 py-1 text-sm ${
        mode === value
          ? "bg-hover font-medium"
          : "text-muted hover:bg-hover"
      }`}
    >
      {label}
    </button>
  );

  return (
    <section className="mx-auto w-full max-w-2xl space-y-4 p-6" aria-label="Ajouter une source">
      <h2 className="text-lg font-semibold">Ajouter une source</h2>
      <div className="flex gap-2" role="group" aria-label="Type de source">
        {tab("feed", "Flux, site ou compte")}
        {tab("page", "Page web suivie")}
        {tab("vuln", "Vulnérabilités")}
      </div>

      {mode === "feed" ? (
        <>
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
              placeholder="exemple.fr, https://exemple.fr/feed ou @chaine"
              value={address}
              onChange={(e) => setAddress(e.target.value)}
              className={`flex-1 ${inputClass}`}
            />
            <button
              type="submit"
              disabled={state.kind === "searching" || !address.trim()}
              className={primaryButton}
            >
              {state.kind === "searching" ? "Recherche…" : "Chercher"}
            </button>
          </form>
          <ul className="space-y-0.5 text-xs text-muted">
            <li>Chaîne YouTube : son adresse ou son @pseudo.</li>
            <li>Mastodon : l'adresse du profil ou @nom@instance.</li>
            <li>Bluesky : l'adresse du profil ou @nom.bsky.social.</li>
            <li>
              Dépôt GitLab, Codeberg, Forgejo ou Gitea : son adresse, puis versions, étiquettes
              ou commits au choix.
            </li>
          </ul>
        </>
      ) : mode === "vuln" ? (
        <AddVulnSource
          busy={adding !== null}
          onAdd={(provider) =>
            void finish(provider.kind, () => addVulnSource(provider, categoryId))
          }
          inputClass={inputClass}
          buttonClass={primaryButton}
        />
      ) : (
        <form onSubmit={previewWatchedPage} className="space-y-2">
          <label className="block text-sm">
            Adresse de la page
            <input
              type="text"
              inputMode="url"
              autoComplete="off"
              spellCheck={false}
              placeholder="https://exemple.fr/actualites"
              value={pageAddress}
              onChange={(e) => setPageAddress(e.target.value)}
              className={`mt-1 block w-full ${inputClass}`}
            />
          </label>
          <label className="block text-sm">
            Sélecteur CSS des liens d'articles
            <input
              type="text"
              autoComplete="off"
              spellCheck={false}
              placeholder="article h2 a"
              value={selector}
              onChange={(e) => setSelector(e.target.value)}
              className={`mt-1 block w-full font-mono ${inputClass}`}
            />
          </label>
          <p className="text-xs text-muted">
            Le sélecteur désigne les liens vers les articles, ou les blocs qui les contiennent.
            Tayori repasse sur la page toutes les 3 heures au plus souvent et crée un article
            par nouveau lien.
          </p>
          <button
            type="submit"
            disabled={state.kind === "searching" || !pageAddress.trim() || !selector.trim()}
            className={primaryButton}
          >
            {state.kind === "searching" ? "Lecture…" : "Aperçu"}
          </button>
        </form>
      )}

      {categories.length > 0 && (
        <label className="flex items-center gap-2 text-sm text-muted">
          Catégorie
          <select
            value={categoryId ?? ""}
            onChange={(e) => setCategoryId(e.target.value ? Number(e.target.value) : null)}
            className="rounded border border-field bg-panel px-2 py-1 text-sm"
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
        <p role="alert" className="text-sm text-danger">
          {state.message}
        </p>
      )}
      {addError && (
        <p role="alert" className="text-sm text-danger">
          {addError}
        </p>
      )}

      {state.kind === "results" && (
        <>
          {state.previews.length > 1 && (
            <p className="text-sm text-muted">
              Ce site propose {state.previews.length} flux : choisissez celui à suivre.
            </p>
          )}
          <ul className="space-y-3">
            {state.previews.map((preview) => (
              <li
                key={preview.feedUrl}
                className="rounded-lg border border-line p-4"
              >
                <div className="flex items-start justify-between gap-4">
                  <div className="min-w-0">
                    <p className="font-medium">{preview.title}</p>
                    <p className="truncate text-xs text-muted" title={preview.feedUrl}>
                      {preview.feedUrl}
                    </p>
                    {isInsecure(preview.feedUrl) && (
                      <p className="text-xs text-warn">{INSECURE_NOTE}</p>
                    )}
                  </div>
                  <button
                    type="button"
                    onClick={() =>
                      finish(preview.feedUrl, () => addSource(preview, preview.title, categoryId))
                    }
                    disabled={adding !== null}
                    aria-label={`Ajouter ${preview.title}`}
                    className={addButton}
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
                        <span className="shrink-0 text-xs text-muted">
                          {formatDate(item.publishedAt)}
                        </span>
                      </li>
                    ))}
                  </ul>
                ) : (
                  <p className="mt-3 text-sm text-muted">Aucun article pour l'instant.</p>
                )}
                {preview.siteUrl && (
                  <p className="mt-2 text-xs text-muted">Site : {hostOf(preview.siteUrl)}</p>
                )}
              </li>
            ))}
          </ul>
        </>
      )}

      {state.kind === "page" && (
        <div className="rounded-lg border border-line p-4">
          <div className="flex items-start justify-between gap-4">
            <div className="min-w-0">
              <p className="font-medium">{state.preview.title}</p>
              <p className="truncate text-xs text-muted" title={state.preview.pageUrl}>
                {state.preview.pageUrl}
              </p>
              {isInsecure(state.preview.pageUrl) && (
                <p className="text-xs text-warn">{INSECURE_NOTE}</p>
              )}
            </div>
            <button
              type="button"
              onClick={() => {
                const { preview, selector: chosen } = state;
                finish(preview.pageUrl, () =>
                  addPage(preview, chosen, preview.title, categoryId),
                );
              }}
              disabled={adding !== null}
              aria-label={`Suivre ${state.preview.title}`}
              className={addButton}
            >
              {adding === state.preview.pageUrl ? "Ajout…" : "Suivre cette page"}
            </button>
          </div>
          <p className="mt-3 text-sm text-muted">
            {state.preview.total > 1 ? `${state.preview.total} liens trouvés` : "1 lien trouvé"}
            {state.preview.total > state.preview.links.length &&
              ` (les ${state.preview.links.length} premiers ci-dessous)`}
          </p>
          <ul
            className="mt-2 space-y-1 text-sm"
            aria-label={`Liens trouvés sur ${state.preview.title}`}
          >
            {state.preview.links.map((link) => (
              <li key={link.url} className="min-w-0">
                <p className="truncate">{link.title}</p>
                <p className="truncate text-xs text-muted">{link.url}</p>
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}
