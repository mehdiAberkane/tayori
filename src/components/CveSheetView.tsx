import { useEffect, useState } from "react";
import { cveSheet, type CveSheet } from "../services/cves";
import type { Article } from "../services/articles";
import { errorMessage } from "../services/sources";
import { formatDate } from "../utils/format";
import { VulnBadges } from "./VulnBadges";

interface Props {
  cve: string;
  sourceNames: ReadonlyMap<number, string>;
  /** Revient à l'article d'où la fiche a été ouverte. */
  onBack: () => void;
  onOpenArticle: (article: Article) => void;
}

/** Fiche d'une CVE : statut, scores, produits touchés et chronologie (TAY-67). */
export function CveSheetView({
  cve,
  sourceNames,
  onBack,
  onOpenArticle,
}: Props) {
  const [sheet, setSheet] = useState<CveSheet | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    setSheet(null);
    setError(null);
    cveSheet(cve)
      .then((s) => {
        if (!cancelled) setSheet(s);
      })
      .catch((err) => {
        if (!cancelled) setError(errorMessage(err));
      });
    return () => {
      cancelled = true;
    };
  }, [cve]);

  return (
    <article className="flex h-full flex-col" aria-label={`Fiche ${cve}`}>
      <header className="space-y-2 border-b border-line px-6 py-4">
        <button
          type="button"
          onClick={onBack}
          className="text-xs text-link hover:underline"
        >
          ← Retour à l'article
        </button>
        <h2 className="text-lg font-semibold">{cve}</h2>
        {sheet && (
          <p className="flex flex-wrap gap-2">
            <VulnBadges
              article={{
                severity: sheet.severity,
                cvss: sheet.cvss,
                epss: sheet.epss,
                exploited: sheet.exploited,
                products: [],
              }}
              detailed
            />
          </p>
        )}
        {error && (
          <p role="alert" className="text-xs text-danger">
            {error}
          </p>
        )}
      </header>
      <div className="flex-1 space-y-4 overflow-y-auto px-6 py-4 text-sm">
        {!sheet && !error && <p className="text-muted">Chargement…</p>}
        {sheet && sheet.products.length > 0 && (
          <section aria-label="Produits touchés">
            <h3 className="mb-1 font-semibold">Produits touchés</h3>
            <ul className="space-y-0.5 text-xs">
              {sheet.products.map((p) => (
                <li key={`${p.ecosystem}/${p.name}/${p.range}`}>
                  {p.ecosystem && (
                    <span className="text-muted">{p.ecosystem} · </span>
                  )}
                  {p.name}
                  {p.range && <span className="text-muted"> ({p.range})</span>}
                </li>
              ))}
            </ul>
          </section>
        )}
        {sheet && (
          <section aria-label="Chronologie">
            <h3 className="mb-1 font-semibold">Chronologie</h3>
            {sheet.articles.length === 0 ? (
              <p className="text-xs text-muted">
                Aucun article ne la cite encore.
              </p>
            ) : (
              <ol className="space-y-1">
                {sheet.articles.map((a) => (
                  <li key={a.id} className="flex items-baseline gap-2 text-xs">
                    <span className="shrink-0 tabular-nums text-muted">
                      {formatDate(a.sortAt)}
                    </span>
                    <button
                      type="button"
                      onClick={() => onOpenArticle(a)}
                      className="min-w-0 text-left hover:underline"
                    >
                      {a.title}
                    </button>
                    <span className="shrink-0 text-muted">
                      {sourceNames.get(a.sourceId)}
                    </span>
                  </li>
                ))}
              </ol>
            )}
          </section>
        )}
      </div>
    </article>
  );
}
