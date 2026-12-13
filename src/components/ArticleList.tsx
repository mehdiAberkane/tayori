import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Article } from "../services/articles";
import { formatRelative } from "../utils/format";
import { VulnBadges } from "./VulnBadges";

/** Hauteur fixe d'une ligne : la liste n'affiche que les lignes visibles. */
export const ROW_HEIGHT = 88;
/** Lignes rendues en plus au-dessus et au-dessous de la zone visible. */
const OVERSCAN = 8;
/** Hauteur supposée quand la fenêtre ne la donne pas encore (premier rendu, tests). */
const FALLBACK_VIEWPORT = 720;
/** On demande la page suivante quand il reste moins de lignes que ça à afficher. */
const LOAD_AHEAD = 30;

interface Props {
  articles: Article[];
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
 * d'origine, m pour lu / non lu, s pour garder « à lire plus tard ».
 */
export function ArticleList({
  articles,
  sourceNames,
  hasMore,
  onLoadMore,
  onOpen,
  onToggleRead,
  onOpenOriginal,
  onToggleKept,
  readingId = null,
  showSource,
}: Props) {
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

  const first = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN);
  const last = Math.min(articles.length, Math.ceil((scrollTop + viewport) / ROW_HEIGHT) + OVERSCAN);

  useEffect(() => {
    if (hasMore && articles.length - last < LOAD_AHEAD) onLoadMore();
  }, [hasMore, articles.length, last, onLoadMore]);

  // Garde la ligne choisie au clavier dans la zone visible.
  function reveal(index: number) {
    const el = scroller.current;
    if (!el) return;
    const top = index * ROW_HEIGHT;
    const height = el.clientHeight || viewport;
    if (top < el.scrollTop) el.scrollTop = top;
    else if (top + ROW_HEIGHT > el.scrollTop + height) el.scrollTop = top + ROW_HEIGHT - height;
    setScrollTop(el.scrollTop);
  }

  // Inscrit pendant le commit : dès qu'une liste est affichée, les touches la voient.
  useLayoutEffect(() => {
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
        case "v":
          event.preventDefault();
          if (article) onOpenOriginal?.(article);
          break;
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const activeId = articles[current] ? `article-${articles[current].id}` : undefined;

  return (
    <div
      ref={scroller}
      onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
      className="relative h-full overflow-y-auto"
      role="listbox"
      aria-label="Articles"
      aria-activedescendant={activeId}
      tabIndex={0}
    >
      <div style={{ height: articles.length * ROW_HEIGHT }} className="relative">
        {articles.slice(first, last).map((article, offset) => {
          const index = first + offset;
          const isSelected = index === current;
          const source = sourceNames.get(article.sourceId);
          const watched = article.watched ?? [];
          const muted = Boolean(article.mutedBy);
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
              style={{ top: index * ROW_HEIGHT, height: ROW_HEIGHT }}
              data-watched={watched.length > 0 || undefined}
              data-muted={muted || undefined}
              className={`absolute inset-x-0 cursor-pointer overflow-hidden border-b border-l-4 border-b-zinc-100 px-4 py-2 dark:border-b-zinc-900 ${
                watched.length > 0 && !muted ? "border-l-amber-400" : "border-l-transparent"
              } ${
                isSelected ? "bg-sky-50 dark:bg-sky-950/40" : "hover:bg-zinc-50 dark:hover:bg-zinc-900"
              } ${muted ? "opacity-60" : ""}`}
            >
              {muted ? (
                // Article replié par un mot-clé masqué : il s'ouvre normalement.
                <p className="truncate text-xs italic text-zinc-500">
                  Masqué (« {article.mutedBy} »){source ? ` · ${source}` : ""}
                </p>
              ) : (
                <>
                  <div className="flex items-baseline gap-2">
                    {!article.isRead && (
                      <span
                        className="h-2 w-2 shrink-0 rounded-full bg-sky-500"
                        aria-label="non lu"
                      />
                    )}
                    <p
                      className={`min-w-0 flex-1 truncate text-sm ${
                        article.isRead ? "text-zinc-500" : "font-semibold"
                      }`}
                    >
                      {article.title || "(sans titre)"}
                    </p>
                    <VulnBadges article={article} />
                    {article.isKept && (
                      <span className="shrink-0 text-xs text-amber-500" aria-label="à lire plus tard">
                        ★
                      </span>
                    )}
                    <span className="shrink-0 text-xs text-zinc-400">
                      {formatRelative(article.publishedAt ?? article.receivedAt)}
                    </span>
                  </div>
                  {showSource && source && (
                    <p className="truncate text-xs text-sky-700 dark:text-sky-400">{source}</p>
                  )}
                  {watched.length > 0 && (
                    <p className="truncate text-xs text-amber-600 dark:text-amber-400">
                      {watched.map((k) => `« ${k} »`).join(" ")}
                    </p>
                  )}
                  {article.summary && (
                    <p className="line-clamp-2 text-xs text-zinc-500">{article.summary}</p>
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
