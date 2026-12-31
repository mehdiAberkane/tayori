import { useState } from "react";
import type { ArticleView } from "../services/reader";
import { errorMessage, type Source } from "../services/sources";
import { FullArticle } from "./FullArticle";

interface Props {
  view: ArticleView;
  sourceKind?: Source["kind"];
  /** L'article vient d'être chargé en entier. Absent : rien n'est proposé. */
  onFullArticle?: (view: ArticleView) => void;
  /** Règle la source pour charger tous ses articles en entier. */
  onAlwaysFull?: () => Promise<void>;
}

/**
 * Article ouvert sans aucun texte : dit pourquoi, et propose d'aller le
 * chercher (TAY-76). À monter avec `key={article.id}`.
 */
export function EmptyArticle({
  view,
  sourceKind,
  onFullArticle,
  onAlwaysFull,
}: Props) {
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const automatic = view.fullText === "automatic";

  async function always() {
    if (!onAlwaysFull) return;
    setSaving(true);
    setError(null);
    try {
      await onAlwaysFull();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="space-y-3">
      <p className="text-muted">
        {view.video
          ? "Cette vidéo n'a pas de description."
          : sourceKind === "page"
            ? "Cette source est une page suivie : elle ne donne que les titres et les liens, pas le texte des articles."
            : "Le flux ne donne pas le contenu de cet article."}
      </p>
      {onFullArticle && (automatic || view.fullText === "available") && (
        <>
          <div className="space-y-1">
            <FullArticle
              articleId={view.article.id}
              automatic={automatic}
              onLoaded={onFullArticle}
              prominent
            />
          </div>
          {automatic ? (
            <p className="text-xs text-muted">
              « Articles entiers » est activé pour cette source. Il se coupe
              dans le menu « ⋯ » de la source.
            </p>
          ) : (
            onAlwaysFull && (
              <div className="space-y-1 text-xs">
                <button
                  type="button"
                  onClick={always}
                  disabled={saving}
                  className="text-link hover:underline disabled:opacity-50"
                >
                  Toujours charger les articles entiers de cette source
                </button>
                <p className="text-muted">
                  À chaque article ouvert, le site verra votre adresse IP et
                  l'heure de lecture.
                </p>
              </div>
            )
          )}
          {error && (
            <p role="alert" className="text-xs text-danger">
              Réglage non enregistré : {error}
            </p>
          )}
        </>
      )}
    </div>
  );
}
