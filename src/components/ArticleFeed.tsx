import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  listArticles,
  markAllRead,
  openArticle,
  setArticleRead,
  PAGE_SIZE,
  type Article,
  type Scope,
} from "../services/articles";
import { errorMessage, type Source } from "../services/sources";
import { ArticleList } from "./ArticleList";
import { Reader } from "./Reader";
import { readArticle, type ArticleView } from "../services/reader";

interface Props {
  scope: Scope;
  /** Titre affiché en tête du fil. */
  title: string;
  sources: Source[];
  /** Change quand il faut recharger la liste (après une actualisation). */
  reloadKey: number;
  /** Appelé quand des articles changent d'état lu / non lu. */
  onReadChanged: () => void;
}

/** Le fil de lecture : charge les articles page par page et gère lu / non lu. */
export function ArticleFeed({
  scope,
  title,
  sources,
  reloadKey,
  onReadChanged,
}: Props) {
  const [unreadOnly, setUnreadOnly] = useState(false);
  const [articles, setArticles] = useState<Article[]>([]);
  const [hasMore, setHasMore] = useState(false);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  /** Article affiché dans le lecteur. */
  const [view, setView] = useState<ArticleView | null>(null);
  // Chaque chargement porte un numéro : une réponse d'un filtre précédent est ignorée.
  const generation = useRef(0);
  const loadingMore = useRef(false);

  const sourceNames = useMemo(
    () => new Map(sources.map((s) => [s.id, s.title])),
    [sources],
  );
  const source =
    scope.kind === "source"
      ? (sources.find((s) => s.id === scope.id) ?? null)
      : null;
  // Le périmètre est comparé par valeur : un objet recréé ne recharge pas la liste.
  const scopeKey = JSON.stringify(scope);
  const filter = useMemo(
    () => ({ scope: JSON.parse(scopeKey) as Scope, unreadOnly }),
    [scopeKey, unreadOnly],
  );

  useEffect(() => {
    const gen = ++generation.current;
    loadingMore.current = false;
    setLoading(true);
    setError(null);
    listArticles(filter, null)
      .then((page) => {
        if (gen !== generation.current) return;
        setArticles(page);
        setHasMore(page.length === PAGE_SIZE);
      })
      .catch((err) => {
        if (gen === generation.current) setError(errorMessage(err));
      })
      .finally(() => {
        if (gen === generation.current) setLoading(false);
      });
  }, [filter, reloadKey]);

  // Changer de périmètre ferme le lecteur ; une actualisation ne le ferme pas.
  useEffect(() => {
    setView(null);
  }, [scopeKey]);

  const loadMore = useCallback(() => {
    if (loadingMore.current || articles.length === 0) return;
    loadingMore.current = true;
    const gen = generation.current;
    listArticles(filter, articles[articles.length - 1])
      .then((page) => {
        if (gen !== generation.current) return;
        setArticles((prev) => [...prev, ...page]);
        setHasMore(page.length === PAGE_SIZE);
      })
      .catch((err) => {
        if (gen === generation.current) setError(errorMessage(err));
      })
      .finally(() => {
        if (gen === generation.current) loadingMore.current = false;
      });
  }, [filter, articles]);

  function setRead(id: number, isRead: boolean) {
    setArticles((prev) =>
      prev.map((a) => (a.id === id ? { ...a, isRead } : a)),
    );
  }

  /** Lit l'article dans le panneau de droite (il devient lu). */
  async function open(article: Article) {
    try {
      setView(await readArticle(article.id));
      if (!article.isRead) {
        setRead(article.id, true);
        onReadChanged();
      }
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  /** Ouvre l'article d'origine dans le navigateur du système (il devient lu). */
  async function openOriginal(article: Article) {
    try {
      await openArticle(article.id);
      if (!article.isRead) {
        setRead(article.id, true);
        onReadChanged();
      }
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  async function toggleRead(article: Article) {
    try {
      await setArticleRead(article.id, !article.isRead);
      setRead(article.id, !article.isRead);
      onReadChanged();
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  async function markAll() {
    try {
      await markAllRead(filter.scope);
      setArticles((prev) => prev.map((a) => ({ ...a, isRead: true })));
      onReadChanged();
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  return (
    <div className="flex h-full">
      <section
        className={`flex h-full flex-col ${view ? "w-2/5 min-w-72 border-r border-zinc-200 dark:border-zinc-800" : "flex-1"}`}
        aria-label="Fil de lecture"
      >
        <header className="flex items-center justify-between gap-2 border-b border-zinc-200 px-4 py-2 dark:border-zinc-800">
          <h2 className="truncate text-sm font-semibold">{title}</h2>
          <div className="flex shrink-0 items-center gap-3 text-xs">
            <label className="flex items-center gap-1">
              <input
                type="checkbox"
                checked={unreadOnly}
                onChange={(e) => setUnreadOnly(e.target.checked)}
              />
              Non lus seulement
            </label>
            <button
              type="button"
              onClick={markAll}
              disabled={articles.length === 0}
              className="rounded px-2 py-0.5 text-sky-600 hover:bg-zinc-100 disabled:opacity-50 dark:hover:bg-zinc-900"
            >
              Tout marquer comme lu
            </button>
          </div>
        </header>
        {source?.lastError && (
          <p className="border-b border-red-200 bg-red-50 px-4 py-1.5 text-xs text-red-700 dark:border-red-900 dark:bg-red-950/40 dark:text-red-300">
            Dernière actualisation en échec : {source.lastError}
          </p>
        )}
        {error && (
          <p
            role="alert"
            className="px-4 py-2 text-sm text-red-600 dark:text-red-400"
          >
            {error}
          </p>
        )}
        <div className="min-h-0 flex-1">
          {loading ? (
            <p className="p-4 text-sm text-zinc-500">Chargement…</p>
          ) : articles.length === 0 ? (
            <p className="p-4 text-sm text-zinc-500">
              {unreadOnly
                ? "Aucune nouveauté : tout est lu."
                : "Aucun article pour l'instant. Actualisez les sources pour aller chercher les nouveautés."}
            </p>
          ) : (
            <ArticleList
              articles={articles}
              sourceNames={sourceNames}
              hasMore={hasMore}
              onLoadMore={loadMore}
              onOpen={open}
              onToggleRead={toggleRead}
              onOpenOriginal={openOriginal}
              readingId={view?.article.id ?? null}
              showSource={scope.kind !== "source"}
            />
          )}
        </div>
        <p className="border-t border-zinc-200 px-4 py-1 text-[11px] text-zinc-400 dark:border-zinc-800">
          j / k : se déplacer · Entrée : lire · v : article d'origine · m : lu /
          non lu
        </p>
      </section>
      {view && (
        <div className="min-w-0 flex-1">
          <Reader
            view={view}
            sourceName={sourceNames.get(view.article.sourceId)}
            onClose={() => setView(null)}
          />
        </div>
      )}
    </div>
  );
}
