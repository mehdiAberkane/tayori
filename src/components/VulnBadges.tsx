import type { Article } from "../services/articles";
import { SEVERITY_LABELS, type Severity } from "../services/vulns";

const COLORS: Record<Severity, string> = {
  low: "bg-hover text-fg",
  medium: "bg-hover text-warn",
  high: "border border-danger text-danger",
  critical: "bg-danger text-page",
};

const PILL = "shrink-0 max-w-full rounded px-1.5 py-0.5 text-[11px] font-medium leading-none";

const decimal = new Intl.NumberFormat("fr-FR", {
  minimumFractionDigits: 1,
  maximumFractionDigits: 1,
});

interface Props {
  article: Pick<Article, "severity" | "cvss" | "epss" | "exploited" | "products">;
  /** Nomme les produits touchés et ajoute l'EPSS, pour le lecteur. */
  detailed?: boolean;
}

/** Pastilles d'une vulnérabilité : produits surveillés, exploitée, sévérité et score. Rien pour un autre article. */
export function VulnBadges({ article, detailed = false }: Props) {
  const { severity, cvss, epss, exploited, products = [] } = article;
  return (
    <>
      {products.length > 0 && (
        <span
          className={`${PILL} bg-accent text-on-accent`}
          title={`Touche vos produits : ${products.join(", ")}`}
        >
          {detailed ? `Vos produits : ${products.join(", ")}` : "Vos produits"}
        </span>
      )}
      {exploited && (
        <span
          className={`${PILL} bg-danger text-page`}
          title="Cite une faille du catalogue KEV de la CISA : elle est exploitée."
        >
          Exploitée
        </span>
      )}
      {severity && (
        <span className={`${PILL} ${COLORS[severity]}`} title="Sévérité et score CVSS (sur 10)">
          {SEVERITY_LABELS[severity]}
          {cvss != null && ` ${decimal.format(cvss)}`}
        </span>
      )}
      {detailed && epss != null && (
        <span
          className={`${PILL} bg-hover text-fg`}
          title="Probabilité d'exploitation dans les 30 jours, selon EPSS"
        >
          EPSS {decimal.format(epss * 100)} %
        </span>
      )}
    </>
  );
}
