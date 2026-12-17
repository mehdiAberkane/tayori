import { useEffect, useState, type FormEvent } from "react";
import { listCategories, type Category } from "../services/categories";
import {
  addRule,
  deleteRule,
  describeRule,
  listRules,
  type Rule,
  type RuleDraft,
} from "../services/rules";
import { errorMessage, type Source } from "../services/sources";
import { SEVERITY_LABELS, type Severity } from "../services/vulns";

const EMPTY: RuleDraft = {
  sourceId: null,
  categoryId: null,
  word: null,
  wholeWord: false,
  minSeverity: null,
  markRead: false,
  keep: false,
  notify: false,
};

const checkbox = "h-4 w-4 accent-accent";
const field = "rounded border border-field bg-panel px-2 py-1";

/** Règles de tri : « si source, mot ou sévérité, alors garder, marquer lu ou notifier ». */
export function RulesPanel({ sources }: { sources: Source[] }) {
  const [rules, setRules] = useState<Rule[]>([]);
  const [categories, setCategories] = useState<Category[]>([]);
  const [draft, setDraft] = useState<RuleDraft>(EMPTY);
  const [error, setError] = useState<string | null>(null);

  // Une source supprimée emporte ses règles.
  useEffect(() => {
    listRules()
      .then(setRules)
      .catch((err) => setError(errorMessage(err)));
    listCategories()
      .then(setCategories)
      .catch((err) => setError(errorMessage(err)));
  }, [sources]);

  const set = (change: Partial<RuleDraft>) => setDraft((d) => ({ ...d, ...change }));
  const word = draft.word?.trim() ? draft.word : null;
  const complete =
    (draft.sourceId !== null ||
      draft.categoryId !== null ||
      word !== null ||
      draft.minSeverity !== null) &&
    (draft.markRead || draft.keep || draft.notify);

  async function add(event: FormEvent) {
    event.preventDefault();
    if (!complete) return;
    setError(null);
    try {
      setRules(await addRule({ ...draft, word }));
      setDraft(EMPTY);
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  async function remove(id: number) {
    setError(null);
    try {
      setRules(await deleteRule(id));
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  function chooseScope(value: string) {
    const [kind, id] = value.split(":");
    set({
      sourceId: kind === "source" ? Number(id) : null,
      categoryId: kind === "category" ? Number(id) : null,
    });
  }

  const scope =
    draft.sourceId !== null
      ? `source:${draft.sourceId}`
      : draft.categoryId !== null
        ? `category:${draft.categoryId}`
        : "";

  return (
    <section className="space-y-2" aria-label="Règles de tri">
      <h3 className="font-medium">Règles de tri</h3>
      <p className="text-xs text-muted">
        Une règle s'applique une fois, à l'arrivée d'un article : ceux déjà reçus ne changent pas.
        Le mot est cherché dans le titre et le résumé, sans tenir compte des accents ni des
        majuscules. Une règle arrête de garder quand la source a déjà 500 articles gardés, et un
        article masqué par un mot-clé n'est jamais notifié.
      </p>
      {error && (
        <p role="alert" className="text-sm text-danger">
          {error}
        </p>
      )}
      <form onSubmit={add} className="space-y-2 text-sm">
        <fieldset className="flex flex-wrap items-center gap-2">
          <legend className="sr-only">Conditions</legend>
          <span aria-hidden="true">Si</span>
          <select
            aria-label="Source ou catégorie"
            value={scope}
            onChange={(e) => chooseScope(e.target.value)}
            className={`max-w-48 ${field}`}
          >
            <option value="">Toutes les sources</option>
            {categories.length > 0 && (
              <optgroup label="Catégories">
                {categories.map((c) => (
                  <option key={c.id} value={`category:${c.id}`}>
                    {c.name}
                  </option>
                ))}
              </optgroup>
            )}
            {sources.length > 0 && (
              <optgroup label="Sources">
                {sources.map((s) => (
                  <option key={s.id} value={`source:${s.id}`}>
                    {s.title}
                  </option>
                ))}
              </optgroup>
            )}
          </select>
          <input
            type="text"
            aria-label="Mot à chercher"
            autoComplete="off"
            placeholder="mot (facultatif)"
            value={draft.word ?? ""}
            onChange={(e) => set({ word: e.target.value })}
            className={`min-w-40 flex-1 outline-none focus:border-accent ${field}`}
          />
          <label className="flex items-center gap-1">
            <input
              type="checkbox"
              className={checkbox}
              checked={draft.wholeWord}
              onChange={(e) => set({ wholeWord: e.target.checked })}
            />
            Mot entier
          </label>
          <select
            aria-label="Sévérité"
            value={draft.minSeverity ?? ""}
            onChange={(e) => set({ minSeverity: (e.target.value || null) as Severity | null })}
            className={field}
          >
            <option value="">Sévérité : toutes</option>
            {(Object.keys(SEVERITY_LABELS) as Severity[]).map((s) => (
              <option key={s} value={s}>
                {SEVERITY_LABELS[s]}
                {s === "critical" ? "" : " ou plus"}
              </option>
            ))}
          </select>
        </fieldset>
        <fieldset className="flex flex-wrap items-center gap-3">
          <legend className="sr-only">Actions</legend>
          <span aria-hidden="true">alors</span>
          <label className="flex items-center gap-1">
            <input
              type="checkbox"
              className={checkbox}
              checked={draft.keep}
              onChange={(e) => set({ keep: e.target.checked })}
            />
            Garder « à lire plus tard »
          </label>
          <label className="flex items-center gap-1">
            <input
              type="checkbox"
              className={checkbox}
              checked={draft.markRead}
              // Un article déjà lu n'est pas annoncé : l'un ou l'autre.
              onChange={(e) =>
                set({ markRead: e.target.checked, ...(e.target.checked && { notify: false }) })
              }
            />
            Marquer lu
          </label>
          <label className="flex items-center gap-1">
            <input
              type="checkbox"
              className={checkbox}
              checked={draft.notify}
              onChange={(e) =>
                set({ notify: e.target.checked, ...(e.target.checked && { markRead: false }) })
              }
            />
            Notifier
          </label>
          <button
            type="submit"
            disabled={!complete}
            className="ml-auto rounded-md bg-accent px-3 py-1.5 font-medium text-on-accent hover:opacity-90 disabled:opacity-50"
          >
            Ajouter la règle
          </button>
        </fieldset>
      </form>
      {rules.length === 0 ? (
        <p className="text-sm text-muted">Aucune règle.</p>
      ) : (
        <ul className="space-y-1 text-sm" aria-label="Règles enregistrées">
          {rules.map((rule) => {
            const text = describeRule(rule, sources, categories);
            return (
              <li key={rule.id} className="flex items-baseline justify-between gap-2">
                <span className="min-w-0 break-words">{text}</span>
                <button
                  type="button"
                  onClick={() => remove(rule.id)}
                  aria-label={`Supprimer la règle : ${text}`}
                  className="shrink-0 rounded px-2 text-xs text-muted hover:bg-hover hover:text-danger"
                >
                  Supprimer
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
