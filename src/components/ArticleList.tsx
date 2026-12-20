import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Article } from "../services/articles";
import { formatRelative } from "../utils/format";
import { VulnBadges } from "./VulnBadges";
import { Thumbnail } from "./Thumbnail";

/** Hauteur fixe d'une ligne : la liste n'affiche que les lignes visibles. */
export const ROW_HEIGHT = 88;
/** Liste compacte : le titre et la source, sans résumé. */
export const COMPACT_ROW_HEIGHT = 52;
/** Carte avec image (TAY-73) : vignette, titre sur deux lignes, source et date. */
export const CARD_IMAGE_HEIGHT = 316;
/** Carte sans image : le titre seul, sans case vide. */
export const CARD_TEXT_HEIGHT = 108;
/** Hauteur de la vignette d'une carte. */
const THUMBNAIL_HEIGHT = 200;
/** Lignes rendues en plus au-dessus et au-dessous de la zone visible. */
const OVERSCAN = 8;
/** Cartes rendues en plus : chacune demande sa vignette, seulement près de l'écran. */
const CARD_OVERSCAN = 2;
/** Hauteur supposée quand la fenêtre ne la donne pas encore (premier rendu, tests). */
const FALLBACK_VIEWPORT = 720;
/** On demande la page suivante quand il reste moins de lignes que ça à afficher. */
const LOAD_AHEAD = 30;

interface Props {
  articles: Article[];
  /** Doublons dépliés sous l'article qui les représente. */
  twins?: ReadonlyMap<number, Article[]>;
  /** Déplie ou replie les autres sources d'un article (touche d). */
  onToggleTwins?: (article: Article) => void;
  sourceNames: Map<number, string>;
  hasMore: boolean;
  onLoadMore: () => void;
  onOpen: (article: Article) => void;
  onToggleRead: (article: Article) => void;
  /** Garde / retire « à lire plus tard » (touche s). */
  onToggleKept?: (article: Article) => void;
  /** Ouvre l'article d'origine dans le navigateur du système (touche v). */
  onOpenOriginal?: (article: Article) => void;
  /** Article affiché dans le lecteur. */
  readingId?: number | null;
  /** Affiche le nom de la source sur chaque ligne (vue « Tous »). */
  showSource: boolean;
  compact?: boolean;
  /** Affichage en cartes : grande image et titre en gros (TAY-73). */
  cards?: boolean;
}

function isTyping(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return (
    target.isContentEditable ||
    target instanceof HTMLInputElement ||
    target instanceof HTMLTextAreaElement ||
    target instanceof HTMLSelectElement
  );
}

/**
 * Liste virtualisée des articles. Tout ce qui vient du flux est affiché comme
 * du texte (React échappe les chaînes) : jamais de HTML interprété.
 * Clavier : j / k pour se déplacer, Entrée pour lire, v pour l'article
 * d'origine, m pour lu / non lu, s pour garder « à lire plus tard », d pour
 * déplier les autres sources qui en parlent.
 */
export function ArticleList({
  articles: groups,
  twins,
  onToggleTwins,
  sourceNames,
  hasMore,
  onLoadMore,
  onOpen,
  onToggleRead,
  onOpenOriginal,
  onToggleKept,
  readingId = null,
  showSource,
  compact = false,
  cards = false,
}: Props) {
  const rowHeight = compact ? COMPACT_ROW_HEIGHT : ROW_HEIGHT;
  const overscan = cards ? CARD_OVERSCAN : OVERSCAN;
  /** Les lignes : chaque article, suivi de ses doublons s'ils sont dépliés. */
  const articles = useMemo(
    () => (twins?.size ? groups.flatMap((a) => [a, ...(twins.get(a.id) ?? [])]) : groups),
    [groups, twins],
  );
  const nested = useMemo(
    () => new Set([...(twins?.values() ?? [])].flatMap((list) => list.map((a) => a.id))),
    [twins],
  );
  /** Haut de chaque ligne, et la hauteur totale en dernier. */
  const offsets = useMemo(() => {
    const tops = [0];
    for (const a of articles) {
      const height = !cards
        ? rowHeight
        : a.hasImage && !a.mutedBy
          ? CARD_IMAGE_HEIGHT
          : CARD_TEXT_HEIGHT;
      tops.push(tops[tops.length - 1] + height);
    }
    return tops;
  }, [articles, cards, rowHeight]);
  /** Ligne qui occupe la hauteur `y` de la liste. */
  const indexAt = (y: number) => {
    let low = 0;
    let high = Math.max(articles.length - 1, 0);
    while (low < high) {
      const mid = Math.ceil((low + high) / 2);
      if (offsets[mid] <= y) low = mid;
      else high = mid - 1;
    }
    return low;
  };
  const scroller = useRef<HTMLDivElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewport, setViewport] = useState(FALLBACK_VIEWPORT);
  const [selected, setSelected] = useState(0);
  const current = Math.min(selected, Math.max(articles.length - 1, 0));

  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const measure = () => setViewport(el.clientHeight || FALLBACK_VIEWPORT);
    measure();
    window.addEventListener("resize", measure);
    return () => window.removeEventListener("resize", measure);
  }, []);

  const first = Math.max(0, indexAt(scrollTop) - overscan);
  const last = Math.min(articles.length, indexAt(scrollTop + viewport) + 1 + overscan);

  useEffect(() => {
    if (hasMore && articles.length - last < LOAD_AHEAD) onLoadMore();
  }, [hasMore, articles.length, last, onLoadMore]);

  // Garde la ligne choisie au clavier dans la zone visible.
  function reveal(index: number) {
    const el = scroller.current;
    if (!el) return;
    const top = offsets[index];
    const bottom = offsets[index + 1];
    const height = el.clientHeight || viewport;
    if (top < el.scrollTop) el.scrollTop = top;
    else if (bottom > el.scrollTop + height) el.scrollTop = bottom - height;
    setScrollTop(el.scrollTop);
  }

  // L'écouteur est inscrit une fois ; il lit ce rendu-ci par une référence,
  // tenue à jour à chaque commit (TAY-61).
  const onKeyRef = useRef<(event: KeyboardEvent) => void>(() => {});
  useLayoutEffect(() => {
    onKeyRef.current = onKey;
    function onKey(event: KeyboardEvent) {
      if (event.ctrlKey || event.metaKey || event.altKey || isTyping(event.target)) return;
      if (articles.length === 0) return;
      const article = articles[current];
      switch (event.key) {
        case "j":
        case "ArrowDown": {
          event.preventDefault();
          const next = Math.min(current + 1, articles.length - 1);
          setSelected(next);
          reveal(next);
          break;
        }
        case "k":
        case "ArrowUp": {
          event.preventDefault();
          const prev = Math.max(current - 1, 0);
          setSelected(prev);
          reveal(prev);
          break;
        }
        case "Enter":
          event.preventDefault();
          if (article) onOpen(article);
          break;
        case "m":
          event.preventDefault();
          if (article) onToggleRead(article);
          break;
        case "s":
          event.preventDefault();
          if (article) onToggleKept?.(article);
          break;
        case "d":
          event.preventDefault();
          if (article && !nested.has(article.id) && (article.sources ?? 1) > 1)
            onToggleTwins?.(article);
          break;
        case "v":
          event.preventDefault();
          if (article) onOpenOriginal?.(article);
          break;
      }
    }
  });
  // Inscrit pendant le commit : dès qu'une liste est affichée, les touches la voient.
  useLayoutEffect(() => {
    const onKey = (event: KeyboardEvent) => onKeyRef.current(event);
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const activeId = articles[current] ? `article-${articles[current].id}` : undefined;

  return (
    <div
      ref={scroller}
      onScroll={(e) => {
        // Un nouveau rendu seulement quand la première ligne change (TAY-61).
        const top = e.currentTarget.scrollTop;
        if (indexAt(top) !== indexAt(scrollTop)) setScrollTop(top);
      }}
      className="relative h-full overflow-y-auto"
      role="listbox"
      aria-label="Articles"
      aria-activedescendant={activeId}
      tabIndex={0}
    >
      <div style={{ height: offsets[articles.length] }} className="relative">
        {articles.slice(first, last).map((article, offset) => {
          const index = first + offset;
          const isSelected = index === current;
          const source = sourceNames.get(article.sourceId);
          const watched = article.watched ?? [];
          const muted = Boolean(article.mutedBy);
          const isTwin = nested.has(article.id);
          const others =
            !isTwin && (article.sources ?? 1) > 1 ? (
              <button
                type="button"
                tabIndex={-1}
                aria-expanded={twins?.has(article.id) ?? false}
                onClick={(e) => {
                  e.stopPropagation();
                  setSelected(index);
                  onToggleTwins?.(article);
                }}
                className="shrink-0 rounded-full bg-hover px-2 text-xs text-fg hover:underline"
              >
                {article.sources} sources en parlent{" "}
                <span aria-hidden>{twins?.has(article.id) ? "▾" : "▸"}</span>
              </button>
            ) : null;
          return (
            <div
              key={article.id}
              id={`article-${article.id}`}
              role="option"
              aria-selected={isSelected}
              data-read={article.isRead}
              aria-current={article.id === readingId ? "true" : undefined}
              onClick={() => {
                setSelected(index);
                onOpen(article);
              }}
              style={{ top: offsets[index], height: offsets[index + 1] - offsets[index] }}
              data-watched={watched.length > 0 || undefined}
              data-muted={muted || undefined}
              data-twin={isTwin || undefined}
              className={`absolute inset-x-0 cursor-pointer overflow-hidden border-b border-l-4 border-b-line ${cards ? "py-3" : "py-2"} pr-4 ${isTwin ? "pl-10" : "pl-4"} ${
                watched.length > 0 && !muted ? "border-l-warn" : "border-l-transparent"
              } ${
                isSelected ? "bg-soft" : "hover:bg-hover"
              } ${muted ? "opacity-60" : ""}`}
            >
              {muted ? (
                // Article replié par un mot-clé masqué : il s'ouvre normalement.
                <div className="flex items-baseline gap-2">
                  <p className="truncate text-xs italic text-muted">
                    Masqué (« {article.mutedBy} »){source ? ` · ${source}` : ""}
                  </p>
                  {others}
                </div>
              ) : cards ? (
                <div className="flex h-full flex-col gap-2">
                  {article.hasImage && (
                    <div className="shrink-0" style={{ height: THUMBNAIL_HEIGHT }}>
                      <Thumbnail articleId={article.id} />
                    </div>
                  )}
                  <p
                    className={`line-clamp-2 text-lg leading-snug ${
                      article.isRead ? "text-muted" : "font-semibold"
                    }`}
                  >
                    {article.title || "(sans titre)"}
                  </p>
                  <div className="flex min-w-0 items-center gap-2 text-xs text-muted">
                    {!article.isRead && (
                      <span
                        className="h-2 w-2 shrink-0 rounded-full bg-accent"
                        aria-label="non lu"
                      />
                    )}
                    {source && <span className="truncate text-link">{source}</span>}
                    <span className="shrink-0">
                      {formatRelative(article.publishedAt ?? article.receivedAt)}
                    </span>
                    <VulnBadges article={article} />
                    {article.isKept && (
                      <span className="shrink-0 text-warn" aria-label="à lire plus tard">
                        ★
                      </span>
                    )}
                    {watched.length > 0 && (
                      <span className="truncate text-warn">
                        {watched.map((k) => `« ${k} »`).join(" ")}
                      </span>
                    )}
                    {others}
                  </div>
                </div>
              ) : (
                <>
                  <div className="flex items-baseline gap-2">
                    {!article.isRead && (
                      <span
                        className="h-2 w-2 shrink-0 rounded-full bg-accent"
                        aria-label="non lu"
                      />
                    )}
                    <p
                      className={`min-w-0 flex-1 truncate text-sm ${
                        article.isRead ? "text-muted" : "font-semibold"
                      }`}
                    >
                      {article.title || "(sans titre)"}
                    </p>
                    <VulnBadges article={article} />
                    {article.isKept && (
                      <span className="shrink-0 text-xs text-warn" aria-label="à lire plus tard">
                        ★
                      </span>
                    )}
                    <span className="shrink-0 text-xs text-muted">
                      {formatRelative(article.publishedAt ?? article.receivedAt)}
                    </span>
                  </div>
                  {/* Compacte, la ligne n'a la place que d'un des deux. */}
                  {((showSource || isTwin) && source && !(compact && watched.length > 0)) ||
                  others ? (
                    <div className="flex items-baseline gap-2">
                      {(showSource || isTwin) && (
                        <p className="truncate text-xs text-link">{source}</p>
                      )}
                      {others}
                    </div>
                  ) : null}
                  {watched.length > 0 && !(compact && others) && (
                    <p className="truncate text-xs text-warn">
                      {watched.map((k) => `« ${k} »`).join(" ")}
                    </p>
                  )}
                  {article.summary && !compact && (
                    <p
                      className={`text-xs text-muted ${
                        // Avec la source et un mot-clé, il reste une ligne.
                        watched.length > 0 && (showSource || others) ? "truncate" : "line-clamp-2"
                      }`}
                    >
                      {article.summary}
                    </p>
                  )}
                </>
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}
