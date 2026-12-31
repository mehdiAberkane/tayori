import {
  createElement,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { openArticle } from "../services/articles";
import { exportArticle } from "../services/export";
import {
  loadArticleImage,
  openArticleLink,
  type ArticleView,
  type ReaderNode,
} from "../services/reader";
import { errorMessage, type Source } from "../services/sources";
import { formatRelative } from "../utils/format";
import { ArticleSummary } from "./ArticleSummary";
import { EmptyArticle } from "./EmptyArticle";
import { FullArticle } from "./FullArticle";
import { VulnBadges } from "./VulnBadges";
import { ReaderHighlights } from "./ReaderHighlights";
import { splitMarks, type Highlight } from "../services/highlights";
import { TRIAGE_LABELS, type Triage } from "../services/articles";

/** Les trois états d'un avis, dans l'ordre des boutons. */
const TRIAGES: [Triage | null, string][] = [
  [null, "À traiter"],
  ["fixed", TRIAGE_LABELS.fixed],
  ["not_affected", TRIAGE_LABELS.not_affected],
];

/**
 * Balises que la fenêtre accepte de construire : la même liste blanche que
 * côté Rust. Une balise inconnue n'est jamais créée, seul son contenu passe.
 */
const TAGS = new Set([
  "p",
  "br",
  "hr",
  "h1",
  "h2",
  "h3",
  "h4",
  "h5",
  "h6",
  "ul",
  "ol",
  "li",
  "dl",
  "dt",
  "dd",
  "blockquote",
  "pre",
  "code",
  "em",
  "strong",
  "u",
  "s",
  "sub",
  "sup",
  "small",
  "mark",
  "figure",
  "figcaption",
  "table",
  "thead",
  "tbody",
  "tfoot",
  "tr",
  "th",
  "td",
  "caption",
  "div",
]);
const VOID_TAGS = new Set(["br", "hr"]);

/** Distance à la zone visible à partir de laquelle une image est demandée. */
const IMAGE_MARGIN = "200px";

function hasImages(nodes: ReaderNode[]): boolean {
  return nodes.some(
    (node) => node.type === "image" || ("children" in node && hasImages(node.children)),
  );
}

/** Image de l'article, demandée à Rust quand elle approche de la zone visible. */
function ReaderImage({
  articleId,
  index,
  alt,
  enabled,
  requested,
}: {
  articleId: number;
  index: number;
  alt: string;
  enabled: boolean;
  requested: boolean;
}) {
  const placeholder = useRef<HTMLSpanElement>(null);
  const [near, setNear] = useState(false);
  const [src, setSrc] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    const el = placeholder.current;
    if (!enabled || near || !el) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) setNear(true);
      },
      { root: el.closest(".reader-content"), rootMargin: IMAGE_MARGIN },
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, [enabled, near]);

  useEffect(() => {
    if (!enabled || !near) return;
    let cancelled = false;
    let url: string | null = null;
    loadArticleImage(articleId, index, requested)
      .then((blob) => {
        if (cancelled) return;
        // Rust ne rend que des images reconnues, montrées par une adresse blob:.
        if (!blob) return setFailed(true);
        url = URL.createObjectURL(blob);
        setSrc(url);
      })
      .catch(() => {
        if (!cancelled) setFailed(true);
      });
    return () => {
      cancelled = true;
      // L'image quitte la page : ses octets sont rendus.
      if (url) URL.revokeObjectURL(url);
    };
  }, [articleId, index, enabled, near, requested]);

  if (src)
    return (
      <img src={src} alt={alt} className="my-2 h-auto max-w-full rounded" />
    );
  return (
    <span
      ref={placeholder}
      className="my-1 inline-block rounded border border-dashed border-field px-2 py-1 text-xs text-muted"
      data-testid="image-placeholder"
    >
      {!enabled
        ? `Image non chargée${alt ? ` : ${alt}` : ""}`
        : failed
          ? `Image indisponible${alt ? ` : ${alt}` : ""}`
          : `Image${alt ? ` : ${alt}` : ""}…`}
    </span>
  );
}

function render(
  nodes: ReaderNode[],
  ctx: {
    articleId: number;
    loadImages: boolean;
    imagesRequested: boolean;
    onLinkError: (msg: string) => void;
    /** Passages surlignés, marqués dans le texte. */
    marks: readonly string[];
  },
): ReactNode[] {
  return nodes.map((node, i) => {
    switch (node.type) {
      case "text": {
        if (ctx.marks.length === 0) return node.text;
        const parts = splitMarks(node.text, ctx.marks);
        if (parts.length === 1 && !parts[0][1]) return node.text;
        return (
          <span key={i}>
            {parts.map(([text, marked], j) =>
              marked ? (
                <mark key={j} className="rounded-sm bg-warn/30 text-fg">
                  {text}
                </mark>
              ) : (
                text
              ),
            )}
          </span>
        );
      }
      case "image":
        return (
          <ReaderImage
            key={`${ctx.articleId}-${node.index}`}
            articleId={ctx.articleId}
            index={node.index}
            alt={node.alt}
            enabled={ctx.loadImages || ctx.imagesRequested}
            requested={ctx.imagesRequested}
          />
        );
      case "link": {
        const open = () => {
          openArticleLink(ctx.articleId, node.index).catch((err) =>
            ctx.onLinkError(errorMessage(err)),
          );
        };
        return (
          // Sans `href` : la fenêtre n'a aucune adresse à charger, quel que soit le
          // geste (clic milieu, menu, glisser). Rust ouvre le navigateur du système.
          <a
            key={i}
            role="link"
            tabIndex={0}
            title={node.href}
            onClick={open}
            onKeyDown={(e) => {
              if (e.key === "Enter") open();
            }}
            className="cursor-pointer text-link underline decoration-field hover:decoration-accent"
          >
            {render(node.children, ctx)}
          </a>
        );
      }
      case "element": {
        if (!TAGS.has(node.tag))
          return <span key={i}>{render(node.children, ctx)}</span>;
        if (VOID_TAGS.has(node.tag)) return createElement(node.tag, { key: i });
        return createElement(
          node.tag,
          { key: i },
          ...render(node.children, ctx),
        );
      }
      default:
        return null;
    }
  });
}

interface Props {
  view: ArticleView;
  sourceName: string | undefined;
  /** Page suivie ou flux : un article vide ne s'explique pas de la même façon. */
  sourceKind?: Source["kind"];
  onClose: () => void;
  /** Garde / retire « à lire plus tard ». */
  onToggleKept?: () => void;
  /** L'article vient d'être chargé en entier. */
  onFullArticle?: (view: ArticleView) => void;
  /** Charge en entier tous les articles de la source, à partir de maintenant. */
  onAlwaysFull?: () => Promise<void>;
  /** Ouvre la fiche d'une CVE citée (TAY-67). */
  onOpenCve?: (cve: string) => void;
  /** Note où en est un avis qui touche un produit surveillé (TAY-68). */
  onTriage?: (triage: Triage | null) => void;
}

/** Panneau de lecture : titre, source, date, contenu nettoyé. */
export function Reader({
  view,
  sourceName,
  sourceKind,
  onClose,
  onToggleKept,
  onFullArticle,
  onAlwaysFull,
  onOpenCve,
  onTriage,
}: Props) {
  const { article } = view;
  /** Rien à lire : le bouton « Charger l'article entier » passe dans le corps. */
  const empty = view.content.length === 0 && !article.summary;
  const [error, setError] = useState<string | null>(null);
  /** Article dont les images ont été demandées : la demande ne vaut que pour lui. */
  const [requestedFor, setRequestedFor] = useState<number | null>(null);
  const imagesRequested = requestedFor === article.id;
  const canLoadImages = !view.loadImages && !imagesRequested && hasImages(view.content);

  /** Surlignages modifiés depuis l'ouverture : ils ne valent que pour leur article. */
  const [edited, setEdited] = useState<{ id: number; list: Highlight[] } | null>(null);
  const highlights =
    edited?.id === article.id ? edited.list : (view.highlights ?? []);
  /** Passage sélectionné à surligner, pour cet article seulement. */
  const [draft, setDraft] = useState<{ id: number; quote: string } | null>(null);
  const content = useRef<HTMLDivElement>(null);

  function highlightSelection() {
    setError(null);
    const selection = window.getSelection();
    const quote = selection?.toString().trim() ?? "";
    const inside =
      !!selection?.anchorNode && !!content.current?.contains(selection.anchorNode);
    if (!quote || !inside) {
      setError("Sélectionnez d'abord un passage du texte.");
      return;
    }
    setDraft({ id: article.id, quote });
  }

  /** Article exporté : la mention disparaît quand on en ouvre un autre. */
  const [exportedId, setExportedId] = useState<number | null>(null);

  async function exportThis() {
    setError(null);
    setExportedId(null);
    try {
      if (await exportArticle(article.id)) setExportedId(article.id);
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  async function openOriginal() {
    setError(null);
    try {
      await openArticle(article.id);
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  return (
    <article className="flex h-full flex-col" aria-label="Lecteur">
      <header className="space-y-1 border-b border-line px-6 py-4">
        <div className="flex items-start justify-between gap-4">
          <h2 className="text-xl font-semibold leading-snug">
            {article.title || "(sans titre)"}
          </h2>
          <button
            type="button"
            onClick={onClose}
            aria-label="Fermer le lecteur"
            className="shrink-0 rounded px-2 text-muted hover:text-fg"
          >
            ✕
          </button>
        </div>
        <p className="text-xs text-muted">
          {[
            sourceName,
            article.author,
            formatRelative(article.publishedAt ?? article.receivedAt),
          ]
            .filter(Boolean)
            .join(" · ")}
        </p>
        {(article.exploited ||
          article.severity ||
          article.epss != null ||
          !!article.products?.length) && (
          <p className="flex flex-wrap gap-2 py-1">
            <VulnBadges article={article} detailed />
          </p>
        )}
        {onTriage && !!article.products?.length && (
          <p
            className="flex flex-wrap items-baseline gap-1.5 py-1 text-xs"
            role="group"
            aria-label="Suivi de l'avis"
          >
            <span className="text-muted">Suivi :</span>
            {TRIAGES.map(([value, label]) => (
              <button
                key={label}
                type="button"
                aria-pressed={(article.triage ?? null) === value}
                onClick={() => onTriage(value)}
                className="rounded px-1.5 py-0.5 hover:bg-hover aria-pressed:bg-accent aria-pressed:text-on-accent"
              >
                {label}
              </button>
            ))}
          </p>
        )}
        {onOpenCve && view.cves && view.cves.length > 0 && (
          <p className="flex flex-wrap items-baseline gap-1.5 py-1 text-xs">
            <span className="text-muted">Failles citées :</span>
            {view.cves.map((cve) => (
              <button
                key={cve}
                type="button"
                onClick={() => onOpenCve(cve)}
                className="rounded bg-hover px-1.5 py-0.5 font-mono text-[11px] text-link hover:underline"
              >
                {cve}
              </button>
            ))}
          </p>
        )}
        {onToggleKept && (
          <button
            type="button"
            onClick={onToggleKept}
            aria-pressed={article.isKept}
            className="mr-3 text-xs text-warn hover:underline"
          >
            {article.isKept ? "★ Gardé pour plus tard" : "☆ Lire plus tard"}
          </button>
        )}
        {article.url && !view.video && (
          <button
            type="button"
            onClick={openOriginal}
            title={article.url}
            className="text-xs text-link hover:underline"
          >
            Ouvrir l'article d'origine
          </button>
        )}
        <button
          type="button"
          onClick={exportThis}
          title="Enregistre l'article dans un fichier Markdown"
          className={`text-xs text-link hover:underline ${article.url && !view.video ? "ml-3" : ""}`}
        >
          Exporter
        </button>
        <button
          type="button"
          // Garde la sélection du texte : le clic ne la défait pas.
          onMouseDown={(e) => e.preventDefault()}
          onClick={highlightSelection}
          title="Surligne le passage sélectionné dans l'article, avec une note si vous voulez"
          className="ml-3 text-xs text-link hover:underline"
        >
          Surligner
        </button>
        {canLoadImages && (
          <button
            type="button"
            onClick={() => setRequestedFor(article.id)}
            title="Les sites qui hébergent les images verront votre adresse IP et l'heure de lecture."
            className="ml-3 text-xs text-link hover:underline"
          >
            Charger les images
          </button>
        )}
        {onFullArticle && !empty && (view.fullText === "available" || view.fullText === "automatic") && (
          <FullArticle
            key={article.id}
            articleId={article.id}
            automatic={view.fullText === "automatic"}
            onLoaded={onFullArticle}
          />
        )}
        {view.summarizer && (
          <ArticleSummary key={`summary-${article.id}`} articleId={article.id} provider={view.summarizer} />
        )}
        {exportedId === article.id && (
          <p role="status" className="text-xs text-muted">
            Article exporté.
          </p>
        )}
        {error && (
          <p role="alert" className="text-xs text-danger">
            {error}
          </p>
        )}
      </header>
      <div ref={content} className="reader-content flex-1 overflow-y-auto px-6 py-4 text-[15px] leading-relaxed">
        {view.video && (
          <button
            type="button"
            onClick={openOriginal}
            title={article.url ?? undefined}
            className="mb-4 rounded bg-accent px-3 py-1.5 text-sm text-on-accent"
          >
            Regarder sur YouTube
          </button>
        )}
        {view.content.length > 0 ? (
          render(view.content, {
            articleId: article.id,
            loadImages: view.loadImages,
            imagesRequested,
            onLinkError: setError,
            marks: highlights.map((h) => h.quote),
          })
        ) : empty ? (
          <EmptyArticle
            key={`empty-${article.id}`}
            view={view}
            sourceKind={sourceKind}
            onFullArticle={onFullArticle}
            onAlwaysFull={onAlwaysFull}
          />
        ) : (
          <p className="text-muted">{article.summary}</p>
        )}
        <ReaderHighlights
          key={article.id}
          articleId={article.id}
          highlights={highlights}
          draft={draft?.id === article.id ? draft.quote : null}
          onDraftClose={() => setDraft(null)}
          onChange={(list) => setEdited({ id: article.id, list })}
        />
      </div>
    </article>
  );
}
