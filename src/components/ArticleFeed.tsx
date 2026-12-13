import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  listArticles,
  markAllRead,
  openArticle,
  setArticleRead,
  setArticleKept,
  PAGE_SIZE,
  type Article,
  type Scope,
} from "../services/articles";
import { errorMessage, type Source } from "../services/sources";
import { ArticleList } from "./ArticleList";
import { Reader } from "./Reader";
import { isVulnSource } from "../services/vulns";
import { readArticle, type ArticleView } from "../services/reader";

/** Délai d'anti-rebond de la recherche. */
export const SEARCH_DEBOUNCE_MS = 250;

interface Props {
  scope: Scope;
  /** Titre affiché en tête du fil. */
  title: string;
  sources: Source[];
  /** Change quand il faut recharger la liste (après une actualisation). */
  reloadKey: number;
  /**
   * Change quand une actualisation en arrière-plan a apporté des articles : le
   * fil propose de les afficher, sans recharger la liste qu'on est en train de lire.
   */
  arrivalsKey?: number;
  /** Appelé quand des articles changent d'état lu / non lu. */
  onReadChanged: () => void;
}

/** Le fil de lecture : charge les articles page par page et gère lu / non lu. */
export function ArticleFeed({
  scope,
  title,
  sources,
  reloadKey,
  arrivalsKey = 0,
  onReadChanged,
}: Props) {
  const [unreadOnly, setUnreadOnly] = useState(false);
  /** Saisie de recherche, et sa valeur après l'anti-rebond. */
  const [searchInput, setSearchInput] = useState("");
  const [search, setSearch] = useState("");
  /** Période : nombre de jours, ou 0 pour toute période. */
  const [periodDays, setPeriodDays] = useState(0);
  /** Seulement les articles qui citent une faille exploitée. */
  const [exploitedChoice, setExploitedOnly] = useState(false);
  // Sans source de vulnérabilités, la case disparaît et le filtre avec elle.
  const tracksVulns = sources.some(isVulnSource);
  const exploitedOnly = exploitedChoice && tracksVulns;
  /** Seulement les avis qui touchent un produit surveillé. */
  const [productsChoice, setProductsOnly] = useState(false);
  const productsOnly = productsChoice && tracksVulns;
  const searchBox = useRef<HTMLInputElement>(null);
  const [articles, setArticles] = useState<Article[]>([]);
  const [hasMore, setHasMore] = useState(false);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  /** Article affiché dans le lecteur. */
  const [view, setView] = useState<ArticleView | null>(null);
  /** Nouveaux articles arrivés en arrière-plan, pas encore affichés. */
  const [arrivals, setArrivals] = useState(0);
  /** Recharge demandée depuis le bandeau des nouveaux articles. */
  const [showKey, setShowKey] = useState(0);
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
    () => ({
      scope: JSON.parse(scopeKey) as Scope,
      unreadOnly,
      search,
      since:
        periodDays > 0
          ? Math.floor(Date.now() / 1000) - periodDays * 86400
          : null,
      exploitedOnly,
      productsOnly,
    }),
    [scopeKey, unreadOnly, search, periodDays, exploitedOnly, productsOnly],
  );

  // Anti-rebond : la recherche part quand la frappe s'arrête.
  useEffect(() => {
    const timer = setTimeout(() => setSearch(searchInput), SEARCH_DEBOUNCE_MS);
    return () => clearTimeout(timer);
  }, [searchInput]);

  // « / » place le curseur dans la recherche.
  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      const target = event.target as HTMLElement | null;
      const typing =
        target instanceof HTMLInputElement ||
        target instanceof HTMLTextAreaElement ||
        target instanceof HTMLSelectElement ||
        target?.isContentEditable;
      if (event.key === "/" && !typing && !event.ctrlKey && !event.metaKey) {
        event.preventDefault();
        searchBox.current?.focus();
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    const gen = ++generation.current;
    loadingMore.current = false;
    setLoading(true);
    setError(null);
    setArrivals(0);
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
  }, [filter, reloadKey, showKey]);

  // Après une actualisation en arrière-plan : on compte, sans toucher à la
  // liste, les articles de la première page qu'elle ne contient pas encore.
  const articlesRef = useRef(articles);
  articlesRef.current = articles;
  useEffect(() => {
    if (arrivalsKey === 0) return;
    const gen = generation.current;
    listArticles(filter, null)
      .then((page) => {
        if (gen !== generation.current) return;
        const shown = new Set(articlesRef.current.map((a) => a.id));
        const fresh = page.filter((a) => !shown.has(a.id)).length;
        if (fresh === 0) return;
        if (articlesRef.current.length === 0) {
          // Rien à lire pour l'instant : la liste se remplit directement.
          setShowKey((k) => k + 1);
        } else {
          setArrivals(fresh);
        }
      })
      .catch(() => {
        // Les nouveautés seront visibles au prochain chargement du fil.
      });
    // Seule une nouvelle arrivée relance ce calcul, pas un changement de filtre.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [arrivalsKey]);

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

  async function toggleKept(article: Article) {
    try {
      await setArticleKept(article.id, !article.isKept);
      setArticles((prev) =>
        prev.map((a) =>
          a.id === article.id ? { ...a, isKept: !article.isKept } : a,
        ),
      );
      setView((v) =>
        v && v.article.id === article.id
          ? { ...v, article: { ...v.article, isKept: !article.isKept } }
          : v,
      );
      onReadChanged();
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  async function markAll() {
    try {
      // Les mêmes articles que ceux affichés : recherche, période et failles comprises.
      await markAllRead(filter);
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
            {tracksVulns && (
              <label
                className="flex items-center gap-1"
                title="Articles qui citent une faille du catalogue KEV de la CISA"
              >
                <input
                  type="checkbox"
                  checked={exploitedOnly}
                  onChange={(e) => setExploitedOnly(e.target.checked)}
                />
                Exploitées seulement
              </label>
            )}
            {tracksVulns && (
              <label
                className="flex items-center gap-1"
                title="Avis qui touchent vos produits (Réglages, « Mes produits »)"
              >
                <input
                  type="checkbox"
                  checked={productsOnly}
                  onChange={(e) => setProductsOnly(e.target.checked)}
                />
                Mes produits seulement
              </label>
            )}
            <button
              type="button"
              onClick={markAll}
              disabled={articles.length === 0}
              className="rounded px-2 py-0.5 text-sky-600 hover:bg-zinc-100 disabled:opacity-50 dark:hover:bg-zinc-900"
            >
              {search.trim() || periodDays > 0 || exploitedOnly || productsOnly
                ? "Marquer les résultats comme lus"
                : "Tout marquer comme lu"}
            </button>
          </div>
        </header>
        <div className="flex items-center gap-2 border-b border-zinc-200 px-4 py-1.5 dark:border-zinc-800">
          <input
            ref={searchBox}
            type="search"
            aria-label="Rechercher dans les articles"
            placeholder="Rechercher…  ( / )"
            value={searchInput}
            maxLength={200}
            onChange={(e) => setSearchInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                setSearchInput("");
                e.currentTarget.blur();
              }
            }}
            className="min-w-0 flex-1 rounded border border-zinc-300 bg-transparent px-2 py-0.5 text-sm dark:border-zinc-700"
          />
          <select
            aria-label="Période"
            value={periodDays}
            onChange={(e) => setPeriodDays(Number(e.target.value))}
            className="rounded border border-zinc-300 bg-transparent px-1 py-0.5 text-xs dark:border-zinc-700"
          >
            <option value={0}>Toute période</option>
            <option value={1}>Dernières 24 h</option>
            <option value={7}>7 derniers jours</option>
            <option value={30}>30 derniers jours</option>
          </select>
        </div>
        {arrivals > 0 && (
          <button
            type="button"
            onClick={() => setShowKey((k) => k + 1)}
            className="border-b border-sky-200 bg-sky-50 px-4 py-1.5 text-left text-xs font-medium text-sky-700 hover:bg-sky-100 dark:border-sky-900 dark:bg-sky-950/40 dark:text-sky-300"
          >
            {arrivals >= PAGE_SIZE
              ? `${PAGE_SIZE} nouveaux articles ou plus`
              : arrivals === 1
                ? "1 nouvel article"
                : `${arrivals} nouveaux articles`}{" "}
            — Afficher
          </button>
        )}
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
              {search.trim()
                ? "Aucun article ne correspond à cette recherche."
                : productsOnly
                  ? "Aucun avis reçu ne touche vos produits (Réglages, « Mes produits »)."
                  : exploitedOnly
                  ? "Aucun article ne cite une faille exploitée connue."
                : scope.kind === "kept"
                  ? "Aucun article gardé : appuyez sur s pour en garder un."
                  : unreadOnly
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
              onToggleKept={toggleKept}
              readingId={view?.article.id ?? null}
              showSource={scope.kind !== "source"}
            />
          )}
        </div>
        <p className="border-t border-zinc-200 px-4 py-1 text-[11px] text-zinc-400 dark:border-zinc-800">
          j / k : se déplacer · Entrée : lire · v : article d'origine · m : lu /
          non lu · s : à lire plus tard · / : chercher
        </p>
      </section>
      {view && (
        <div className="min-w-0 flex-1">
          <Reader
            view={view}
            sourceName={sourceNames.get(view.article.sourceId)}
            onClose={() => setView(null)}
            onToggleKept={() => toggleKept(view.article)}
          />
        </div>
      )}
    </div>
  );
}
