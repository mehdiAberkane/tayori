import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  listArticles,
  listArticleTwins,
  markAllRead,
  openArticle,
  setArticleRead,
  setArticleKept,
  setArticleTriage,
  PAGE_SIZE,
  type Article,
  type Scope,
  type Triage,
} from "../services/articles";
import { exportArticles } from "../services/export";
import { errorMessage, setSourceLoadFull, type Source } from "../services/sources";
import { ArticleList } from "./ArticleList";
import { CveSheetView } from "./CveSheetView";
import { feedCards, setFeedCards } from "../services/cards";
import { Reader } from "./Reader";
import { isVulnSource } from "../services/vulns";
import { readArticle, type ArticleView } from "../services/reader";
import {
  MAX_SAVED_NAME_CHARS,
  saveSearch,
  type SearchPreset,
} from "../services/searches";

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
  /** Liste compacte (réglage d'apparence). */
  compact?: boolean;
  /** Appelé quand des articles changent d'état lu / non lu. */
  onReadChanged: () => void;
  /** Recherche enregistrée à remettre dans le fil (TAY-66). */
  preset?: SearchPreset | null;
  /** Une recherche vient d'être enregistrée. */
  onSearchSaved?: () => void;
  /** Un réglage de source a changé depuis le lecteur. */
  onSourcesChanged?: () => void;
}

/** Le fil de lecture : charge les articles page par page et gère lu / non lu. */
export function ArticleFeed({
  scope,
  title,
  sources,
  reloadKey,
  arrivalsKey = 0,
  compact = false,
  onReadChanged,
  preset = null,
  onSearchSaved,
  onSourcesChanged,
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
  /** Parmi eux, ceux qui restent à traiter (TAY-68). */
  const [pendingChoice, setPendingOnly] = useState(false);
  const pendingOnly = pendingChoice && productsOnly;
  const searchBox = useRef<HTMLInputElement>(null);
  const [articles, setArticles] = useState<Article[]>([]);
  /** Groupes dépliés : les doublons, par article qui les représente. */
  const [twins, setTwins] = useState<ReadonlyMap<number, Article[]>>(new Map());
  const [hasMore, setHasMore] = useState(false);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  /** Résultat du dernier export, jusqu'au prochain changement de liste. */
  const [exported, setExported] = useState<string | null>(null);
  const [exporting, setExporting] = useState(false);
  /** Article affiché dans le lecteur. */
  const [view, setView] = useState<ArticleView | null>(null);
  /** Affichage en cartes, retenu dans les réglages (TAY-73). */
  const [cards, setCards] = useState(false);
  useEffect(() => {
    let cancelled = false;
    feedCards()
      .then((on) => {
        if (!cancelled) setCards(on);
      })
      .catch(() => {
        // Sans réponse, la liste reste affichée.
      });
    return () => {
      cancelled = true;
    };
  }, []);

  async function toggleCards() {
    try {
      await setFeedCards(!cards);
      setCards(!cards);
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  /** « Articles entiers » pour la source de l'article ouvert, qui se charge aussitôt. */
  async function alwaysFull({ id, sourceId }: Article) {
    await setSourceLoadFull(sourceId, true);
    onSourcesChanged?.();
    setView((v) =>
      v?.article.id === id && v.fullText === "available" ? { ...v, fullText: "automatic" } : v,
    );
  }

  /** Fiche de CVE ouverte depuis le lecteur, à la place de l'article. */
  const [cve, setCve] = useState<string | null>(null);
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
      pendingOnly,
    }),
    [scopeKey, unreadOnly, search, periodDays, exploitedOnly, productsOnly, pendingOnly],
  );

  /** Nom en cours de saisie pour enregistrer la recherche ; `null` : fermé. */
  const [naming, setNaming] = useState<string | null>(null);
  const [saved, setSaved] = useState<string | null>(null);

  // Une recherche enregistrée ouverte remplace la recherche et les filtres.
  const presetNonce = preset?.nonce;
  useEffect(() => {
    if (!preset) return;
    setSearchInput(preset.search);
    setSearch(preset.search);
    setExploitedOnly(preset.exploitedOnly);
    setProductsOnly(preset.productsOnly);
    setPendingOnly(false);
    setPeriodDays(0);
    setNaming(null);
    setSaved(null);
    // Seul un nouveau `nonce` réapplique la recherche.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [presetNonce]);

  const searching = search.trim() !== "" || exploitedOnly || productsOnly;

  async function saveCurrent(event: React.FormEvent) {
    event.preventDefault();
    if (naming === null) return;
    try {
      const s = await saveSearch(
        naming,
        filter.scope,
        search,
        exploitedOnly,
        productsOnly,
      );
      setNaming(null);
      setSaved(`Recherche « ${s.name} » enregistrée.`);
      onSearchSaved?.();
    } catch (err) {
      setError(errorMessage(err));
    }
  }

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
    setExported(null);
    listArticles(filter, null)
      .then((page) => {
        if (gen !== generation.current) return;
        setArticles(page);
        setTwins(new Map());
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
        // Lu ou gardé sur un autre ordinateur : l'état affiché suit.
        const states = new Map(page.map((a) => [a.id, a]));
        setArticles((prev) =>
          prev.map((a) => {
            const now = states.get(a.id);
            return now && (now.isRead !== a.isRead || now.isKept !== a.isKept)
              ? { ...a, isRead: now.isRead, isKept: now.isKept }
              : a;
          }),
        );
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

  /** Change des articles affichés, doublons dépliés compris. */
  function updateShown(change: (a: Article) => Article) {
    setArticles((prev) => prev.map(change));
    setTwins((prev) => new Map([...prev].map(([id, list]) => [id, list.map(change)])));
  }

  /** Comme côté Rust : lire un article lit aussi ses doublons de même adresse. */
  function setRead(article: Article, isRead: boolean) {
    const { id, groupId, urlKey } = article;
    const twin = (a: Article) =>
      groupId != null && urlKey != null && a.groupId === groupId && a.urlKey === urlKey;
    updateShown((a) => (a.id === id || (isRead && twin(a)) ? { ...a, isRead } : a));
  }

  /** Déplie ou replie les autres sources d'un article. */
  async function toggleTwins(article: Article) {
    if (twins.has(article.id)) {
      setTwins((prev) => new Map([...prev].filter(([id]) => id !== article.id)));
      return;
    }
    const gen = generation.current;
    try {
      const list = await listArticleTwins(article.id);
      if (gen === generation.current) setTwins((prev) => new Map(prev).set(article.id, list));
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  /** Lit l'article dans le panneau de droite (il devient lu). */
  async function open(article: Article) {
    try {
      setView(await readArticle(article.id));
      setCve(null);
      if (!article.isRead) {
        setRead(article, true);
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
        setRead(article, true);
        onReadChanged();
      }
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  async function toggleRead(article: Article) {
    try {
      await setArticleRead(article.id, !article.isRead);
      setRead(article, !article.isRead);
      onReadChanged();
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  async function toggleKept(article: Article) {
    try {
      await setArticleKept(article.id, !article.isKept);
      updateShown((a) => (a.id === article.id ? { ...a, isKept: !article.isKept } : a));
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

  /** Note où en est un avis qui touche un produit surveillé. */
  async function changeTriage(article: Article, triage: Triage | null) {
    try {
      await setArticleTriage(article.id, triage);
      updateShown((a) => (a.id === article.id ? { ...a, triage } : a));
      setView((v) =>
        v && v.article.id === article.id ? { ...v, article: { ...v.article, triage } } : v,
      );
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  /** Exporte en Markdown les articles affichés, pages suivantes comprises. */
  async function exportShown() {
    setError(null);
    setExported(null);
    setExporting(true);
    const gen = generation.current;
    try {
      const report = await exportArticles(filter);
      if (!report || gen !== generation.current) return;
      setExported(
        report.truncated
          ? `Les ${report.articles} articles les plus récents ont été exportés.`
          : report.articles > 1
            ? `${report.articles} articles exportés.`
            : "1 article exporté.",
      );
    } catch (err) {
      if (gen === generation.current) setError(errorMessage(err));
    } finally {
      setExporting(false);
    }
  }

  async function markAll() {
    try {
      // Les mêmes articles que ceux affichés : recherche, période et failles comprises.
      await markAllRead(filter);
      // Un doublon d'un autre périmètre n'a pas été marqué : il reste tel quel.
      setArticles((prev) => prev.map((a) => ({ ...a, isRead: true })));
      setTwins(new Map());
      onReadChanged();
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  return (
    <div className="flex h-full">
      <section
        className={`flex h-full flex-col ${view ? "w-2/5 min-w-72 border-r border-line" : "flex-1"}`}
        aria-label="Fil de lecture"
      >
        <header className="flex items-center justify-between gap-2 border-b border-line px-4 py-3">
          <h2 className="truncate text-base font-semibold">{title}</h2>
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
            {productsOnly && (
              <label
                className="flex items-center gap-1"
                title="Avis ni corrigés ni marqués « non concerné »"
              >
                <input
                  type="checkbox"
                  checked={pendingOnly}
                  onChange={(e) => setPendingOnly(e.target.checked)}
                />
                À traiter seulement
              </label>
            )}
            <button
              type="button"
              onClick={markAll}
              disabled={articles.length === 0}
              className="rounded px-2 py-0.5 text-link hover:bg-hover disabled:opacity-50"
            >
              {search.trim() || periodDays > 0 || exploitedOnly || productsOnly
                ? "Marquer les résultats comme lus"
                : "Tout marquer comme lu"}
            </button>
          </div>
        </header>
        <div className="flex flex-wrap items-center gap-2 border-b border-line px-4 py-2">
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
            className="min-w-40 flex-1 rounded border border-field bg-panel px-2 py-1 text-sm"
          />
          <select
            aria-label="Période"
            value={periodDays}
            onChange={(e) => setPeriodDays(Number(e.target.value))}
            className="rounded border border-field bg-panel px-1 py-1 text-xs"
          >
            <option value={0}>Toute période</option>
            <option value={1}>Dernières 24 h</option>
            <option value={7}>7 derniers jours</option>
            <option value={30}>30 derniers jours</option>
          </select>
          <button
            type="button"
            onClick={exportShown}
            disabled={exporting || loading || articles.length === 0}
            title="Enregistre les articles affichés (titre, lien, source, résumé) dans un fichier Markdown"
            className="shrink-0 rounded px-2 py-1 text-xs text-link hover:bg-hover disabled:opacity-50"
          >
            Exporter
          </button>
          <button
            type="button"
            onClick={() => void toggleCards()}
            aria-pressed={cards}
            title={
              cards
                ? "Revenir à la liste"
                : "Grandes cartes avec l'image de chaque article. Les sites qui hébergent les images verront votre adresse IP."
            }
            className="shrink-0 rounded px-2 py-1 text-xs text-link hover:bg-hover"
          >
            {cards ? "Liste" : "Cartes"}
          </button>
          {searching && naming === null && (
            <button
              type="button"
              onClick={() => {
                setSaved(null);
                setNaming(search.trim());
              }}
              className="shrink-0 rounded px-2 py-1 text-xs text-link hover:bg-hover"
            >
              Enregistrer la recherche
            </button>
          )}
        </div>
        {naming !== null && (
          <form
            onSubmit={saveCurrent}
            className="flex items-center gap-2 border-b border-line px-4 py-2 text-xs"
          >
            <input
              autoFocus
              aria-label="Nom de la recherche"
              value={naming}
              maxLength={MAX_SAVED_NAME_CHARS}
              onChange={(e) => setNaming(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") setNaming(null);
              }}
              className="min-w-40 flex-1 rounded border border-field bg-panel px-2 py-1 text-sm"
            />
            <button
              type="submit"
              disabled={naming.trim() === ""}
              className="rounded bg-accent px-2 py-1 text-page disabled:opacity-50"
            >
              Enregistrer
            </button>
            <button
              type="button"
              onClick={() => setNaming(null)}
              className="rounded px-2 py-1 text-muted"
            >
              Annuler
            </button>
          </form>
        )}
        {saved && (
          <p role="status" className="border-b border-line px-4 py-1.5 text-xs text-ok">
            {saved}
          </p>
        )}
        {arrivals > 0 && (
          <button
            type="button"
            onClick={() => setShowKey((k) => k + 1)}
            className="border-b border-line bg-soft px-4 py-1.5 text-left text-xs font-medium text-link hover:bg-hover"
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
          <p className="border-b border-line bg-hover px-4 py-1.5 text-xs text-danger">
            Dernière actualisation en échec : {source.lastError}
          </p>
        )}
        {exported && (
          <p role="status" className="border-b border-line px-4 py-1.5 text-xs text-muted">
            {exported}
          </p>
        )}
        {error && (
          <p
            role="alert"
            className="px-4 py-2 text-sm text-danger"
          >
            {error}
          </p>
        )}
        <div className="min-h-0 flex-1">
          {loading ? (
            <p className="p-4 text-sm text-muted">Chargement…</p>
          ) : articles.length === 0 ? (
            <p className="p-4 text-sm text-muted">
              {search.trim()
                ? "Aucun article ne correspond à cette recherche."
                : pendingOnly
                  ? "Aucun avis à traiter sur vos produits."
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
              twins={twins}
              onToggleTwins={toggleTwins}
              sourceNames={sourceNames}
              hasMore={hasMore}
              onLoadMore={loadMore}
              onOpen={open}
              onToggleRead={toggleRead}
              onOpenOriginal={openOriginal}
              onToggleKept={toggleKept}
              readingId={view?.article.id ?? null}
              showSource={scope.kind !== "source"}
              compact={compact}
              cards={cards}
            />
          )}
        </div>
        <p className="border-t border-line px-4 py-1 text-[11px] text-muted">
          j / k : se déplacer · Entrée : lire · v : article d'origine · m : lu /
          non lu · s : à lire plus tard · d : autres sources · / : chercher
        </p>
      </section>
      {view && cve && (
        <div className="min-w-0 flex-1">
          <CveSheetView
            cve={cve}
            sourceNames={sourceNames}
            onBack={() => setCve(null)}
            onOpenArticle={(a) => void open(a)}
          />
        </div>
      )}
      {view && !cve && (
        <div className="min-w-0 flex-1">
          <Reader
            view={view}
            sourceName={sourceNames.get(view.article.sourceId)}
            sourceKind={sources.find((s) => s.id === view.article.sourceId)?.kind}
            onClose={() => setView(null)}
            onToggleKept={() => toggleKept(view.article)}
            onFullArticle={(full) =>
              // Un autre article a pu être ouvert entre-temps.
              setView((v) => (v?.article.id === full.article.id ? full : v))
            }
            onAlwaysFull={() => alwaysFull(view.article)}
            onOpenCve={setCve}
            onTriage={(triage) => void changeTriage(view.article, triage)}
          />
        </div>
      )}
    </div>
  );
}
