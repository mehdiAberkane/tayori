import { useEffect, useState, type FormEvent } from "react";
import {
  addKeyword,
  deleteKeyword,
  getAutostart,
  listKeywords,
  setAutostart,
  setCategoryNotify,
  setSourceNotify,
  type Keyword,
  type KeywordMode,
} from "../services/alerts";
import { listCategories, type Category } from "../services/categories";
import { errorMessage, type Source } from "../services/sources";

interface Props {
  sources: Source[];
  /** Les sources ont changé (réglage de notification) : à recharger. */
  onChanged: () => void;
}

const checkbox = "h-4 w-4 accent-sky-600";

/**
 * Mots-clés suivis ou masqués, notifications par catégorie et par source
 * (coupées par défaut), lancement au démarrage de Windows.
 */
export function AlertsPanel({ sources, onChanged }: Props) {
  const [keywords, setKeywords] = useState<Keyword[]>([]);
  const [categories, setCategories] = useState<Category[]>([]);
  const [autostart, setAutostartState] = useState<boolean | null>(null);
  const [word, setWord] = useState("");
  const [mode, setMode] = useState<KeywordMode>("watch");
  const [wholeWord, setWholeWord] = useState(false);
  const [notify, setNotify] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    listKeywords()
      .then(setKeywords)
      .catch((err) => setError(errorMessage(err)));
    listCategories()
      .then(setCategories)
      .catch((err) => setError(errorMessage(err)));
    // Sans lancement au démarrage possible, la case reste cachée.
    getAutostart()
      .then(setAutostartState)
      .catch(() => setAutostartState(null));
  }, []);

  async function run<T>(action: () => Promise<T>): Promise<T | undefined> {
    setError(null);
    try {
      return await action();
    } catch (err) {
      setError(errorMessage(err));
      return undefined;
    }
  }

  async function add(event: FormEvent) {
    event.preventDefault();
    if (!word.trim()) return;
    const list = await run(() => addKeyword(word, mode, wholeWord, mode === "watch" && notify));
    if (list) {
      setKeywords(list);
      setWord("");
    }
  }

  async function remove(id: number) {
    const list = await run(() => deleteKeyword(id));
    if (list) setKeywords(list);
  }

  async function toggleCategory(category: Category, value: boolean) {
    const ok = await run(() => setCategoryNotify(category.id, value));
    if (ok !== undefined) {
      setCategories((prev) =>
        prev.map((c) => (c.id === category.id ? { ...c, notify: value } : c)),
      );
    }
  }

  async function toggleSource(source: Source, value: boolean) {
    const ok = await run(() => setSourceNotify(source.id, value));
    if (ok !== undefined) onChanged();
  }

  async function toggleAutostart(value: boolean) {
    const state = await run(() => setAutostart(value));
    if (state !== undefined) setAutostartState(state);
  }

  return (
    <section className="space-y-6" aria-label="Mots-clés et notifications">
      {error && (
        <p role="alert" className="text-sm text-red-600 dark:text-red-400">
          {error}
        </p>
      )}

      <div className="space-y-2">
        <h3 className="font-medium">Mots-clés</h3>
        <p className="text-xs text-zinc-500">
          Suivi : l'article est mis en avant dans le fil. Masqué : l'article est replié. Les
          accents et les majuscules ne comptent pas.
        </p>
        <form onSubmit={add} className="flex flex-wrap items-center gap-2 text-sm">
          <label className="sr-only" htmlFor="keyword-word">
            Mot-clé
          </label>
          <input
            id="keyword-word"
            type="text"
            autoComplete="off"
            placeholder="CVE, Tauri, un titre d'anime…"
            value={word}
            onChange={(e) => setWord(e.target.value)}
            className="min-w-0 flex-1 rounded-md border border-zinc-300 bg-transparent px-3 py-1.5 outline-none focus:border-sky-500 dark:border-zinc-700"
          />
          <label className="flex items-center gap-1">
            <span className="sr-only">Rôle du mot-clé</span>
            <select
              value={mode}
              onChange={(e) => setMode(e.target.value as KeywordMode)}
              className="rounded border border-zinc-300 bg-transparent px-2 py-1 dark:border-zinc-700"
            >
              <option value="watch">Suivre</option>
              <option value="mute">Masquer</option>
            </select>
          </label>
          <label className="flex items-center gap-1">
            <input
              type="checkbox"
              className={checkbox}
              checked={wholeWord}
              onChange={(e) => setWholeWord(e.target.checked)}
            />
            Mot entier
          </label>
          <label className={`flex items-center gap-1 ${mode === "mute" ? "opacity-50" : ""}`}>
            <input
              type="checkbox"
              className={checkbox}
              checked={mode === "watch" && notify}
              disabled={mode === "mute"}
              onChange={(e) => setNotify(e.target.checked)}
            />
            Notifier
          </label>
          <button
            type="submit"
            disabled={!word.trim()}
            className="rounded-md bg-sky-600 px-3 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-50"
          >
            Ajouter
          </button>
        </form>
        {keywords.length === 0 ? (
          <p className="text-sm text-zinc-500">Aucun mot-clé.</p>
        ) : (
          <ul className="space-y-1 text-sm" aria-label="Mots-clés enregistrés">
            {keywords.map((k) => (
              <li key={k.id} className="flex items-center justify-between gap-2">
                <span className="min-w-0 truncate">
                  « {k.word} »{" "}
                  <span className="text-xs text-zinc-500">
                    {k.mode === "watch" ? "suivi" : "masqué"}
                    {k.wholeWord && " · mot entier"}
                    {k.notify && " · notifie"}
                  </span>
                </span>
                <button
                  type="button"
                  onClick={() => remove(k.id)}
                  aria-label={`Supprimer le mot-clé ${k.word}`}
                  className="shrink-0 rounded px-2 text-xs text-zinc-500 hover:bg-zinc-100 hover:text-red-600 dark:hover:bg-zinc-900"
                >
                  Supprimer
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>

      <div className="space-y-2">
        <h3 className="font-medium">Notifications</h3>
        <p className="text-xs text-zinc-500">
          Coupées par défaut. Les nouveaux articles d'une actualisation donnent une seule
          notification, même s'ils sont nombreux. Tayori continue d'actualiser quand sa fenêtre
          est fermée (icône dans la zone de notification).
        </p>
        {categories.length > 0 && (
          <fieldset className="space-y-1 text-sm">
            <legend className="text-xs text-zinc-500">Par catégorie</legend>
            {categories.map((c) => (
              <label key={c.id} className="flex items-center gap-2">
                <input
                  type="checkbox"
                  className={checkbox}
                  checked={c.notify ?? false}
                  onChange={(e) => toggleCategory(c, e.target.checked)}
                  aria-label={`Notifier la catégorie ${c.name}`}
                />
                {c.name}
              </label>
            ))}
          </fieldset>
        )}
        {sources.length > 0 ? (
          <fieldset className="space-y-1 text-sm">
            <legend className="text-xs text-zinc-500">Par source</legend>
            {sources.map((s) => (
              <label key={s.id} className="flex items-center gap-2">
                <input
                  type="checkbox"
                  className={checkbox}
                  checked={s.notify ?? false}
                  onChange={(e) => toggleSource(s, e.target.checked)}
                  aria-label={`Notifier la source ${s.title}`}
                />
                <span className="truncate">{s.title}</span>
              </label>
            ))}
          </fieldset>
        ) : (
          <p className="text-sm text-zinc-500">Aucune source.</p>
        )}
      </div>

      {autostart !== null && (
        <label className="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            className={checkbox}
            checked={autostart}
            onChange={(e) => toggleAutostart(e.target.checked)}
          />
          Lancer Tayori au démarrage de Windows, dans la zone de notification
        </label>
      )}
    </section>
  );
}
