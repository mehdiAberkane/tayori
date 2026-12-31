import { useCallback, useEffect, useRef, useState } from "react";
import { loadFullArticle, type ArticleView } from "../services/reader";
import { errorMessage } from "../services/sources";

/** Attente avant un chargement automatique : parcourir les articles n'envoie pas une demande à chacun. */
export const AUTO_LOAD_DELAY_MS = 400;

interface Props {
  articleId: number;
  /** La source est réglée pour charger ses articles en entier. */
  automatic: boolean;
  onLoaded: (view: ArticleView) => void;
  /** Bouton plein, dans un article vide ; sinon un lien parmi les actions. */
  prominent?: boolean;
}

/** Bouton « Charger l'article entier ». À monter avec `key={articleId}`. */
export function FullArticle({ articleId, automatic, onLoaded, prominent = false }: Props) {
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const mounted = useRef(true);
  const loaded = useRef(onLoaded);
  /** Demande en cours : passer en automatique pendant ce temps n'en envoie pas une autre. */
  const busy = useRef(false);

  useEffect(() => {
    loaded.current = onLoaded;
  });

  const load = useCallback(async () => {
    if (busy.current) return;
    busy.current = true;
    setLoading(true);
    setError(null);
    try {
      const view = await loadFullArticle(articleId);
      if (mounted.current) loaded.current(view);
    } catch (err) {
      if (mounted.current) setError(errorMessage(err));
    } finally {
      busy.current = false;
      if (mounted.current) setLoading(false);
    }
  }, [articleId]);

  useEffect(() => {
    mounted.current = true;
    const timer = automatic ? setTimeout(() => void load(), AUTO_LOAD_DELAY_MS) : undefined;
    return () => {
      mounted.current = false;
      clearTimeout(timer);
    };
  }, [automatic, load]);

  return (
    <>
      <button
        type="button"
        onClick={load}
        disabled={loading}
        title="Va chercher la page de l'article. Le site verra votre adresse IP et l'heure de lecture."
        className={
          prominent
            ? "rounded bg-accent px-3 py-1.5 text-sm text-on-accent disabled:opacity-50"
            : "ml-3 text-xs text-link hover:underline disabled:opacity-50"
        }
      >
        {loading ? "Chargement de l'article…" : "Charger l'article entier"}
      </button>
      {error && (
        <p role="alert" className="text-xs text-danger">
          Article entier non chargé : {error}
        </p>
      )}
    </>
  );
}
