import { useEffect, useRef, useState } from "react";
import { errorMessage } from "../services/sources";
import { cancelSummary, summarizeArticle, type AiProvider, type Summary } from "../services/summary";

interface Props {
  articleId: number;
  provider: AiProvider;
}

/**
 * Bouton « Résumer » et son résultat. À monter avec `key={articleId}` : changer
 * d'article arrête le résumé en cours.
 */
export function ArticleSummary({ articleId, provider }: Props) {
  const [summary, setSummary] = useState<Summary | null>(null);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** Demande en cours : le résultat d'une demande annulée est ignoré. */
  const request = useRef(0);
  const pending = useRef(false);

  function stop() {
    request.current += 1;
    if (!pending.current) return;
    pending.current = false;
    cancelSummary().catch(() => {
      // Le résultat est ignoré de toute façon.
    });
  }

  useEffect(() => stop, []);

  async function start() {
    const id = ++request.current;
    pending.current = true;
    setRunning(true);
    setError(null);
    try {
      const result = await summarizeArticle(articleId);
      if (id === request.current) setSummary(result);
    } catch (err) {
      if (id === request.current) setError(errorMessage(err));
    } finally {
      if (id === request.current) {
        pending.current = false;
        setRunning(false);
      }
    }
  }

  return (
    <div className="space-y-2 pt-1">
      <button
        type="button"
        onClick={() => {
          if (running) {
            stop();
            setRunning(false);
          } else {
            void start();
          }
        }}
        title={
          provider === "claude"
            ? "Le titre et le texte de l'article seront envoyés à Anthropic, avec votre clé. Chaque résumé est payant."
            : "Résumé par Ollama, sur ce PC : l'article n'est envoyé nulle part."
        }
        className="text-xs text-link hover:underline"
      >
        {running ? "Annuler le résumé" : summary ? "Résumer à nouveau" : "Résumer"}
      </button>
      <p role="status" className="text-xs text-muted">
        {running ? "Résumé en cours…" : ""}
      </p>
      {error && (
        <p role="alert" className="text-xs text-danger">
          {error}
        </p>
      )}
      {summary && (
        <section
          aria-label="Résumé"
          className="max-h-64 space-y-2 overflow-y-auto rounded-md border border-line bg-panel p-3 text-sm"
        >
          <p className="whitespace-pre-wrap break-words">{summary.text}</p>
          <p className="text-xs text-muted">
            Écrit par {summary.provider === "claude" ? "Claude" : "un modèle local"}, qui peut se
            tromper ou se laisser influencer par l'article.
            {summary.truncated && " L'article est long : seul son début a été lu."}
          </p>
        </section>
      )}
    </div>
  );
}
