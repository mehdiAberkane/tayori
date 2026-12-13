import type { Article } from "../services/articles";
import { SEVERITY_LABELS, type Severity } from "../services/vulns";

const COLORS: Record<Severity, string> = {
  low: "bg-zinc-200 text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300",
  medium: "bg-yellow-100 text-yellow-800 dark:bg-yellow-950 dark:text-yellow-300",
  high: "bg-orange-100 text-orange-800 dark:bg-orange-950 dark:text-orange-300",
  critical: "bg-red-100 text-red-800 dark:bg-red-950 dark:text-red-300",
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
          className={`${PILL} bg-sky-600 text-white`}
          title={`Touche vos produits : ${products.join(", ")}`}
        >
          {detailed ? `Vos produits : ${products.join(", ")}` : "Vos produits"}
        </span>
      )}
      {exploited && (
        <span
          className={`${PILL} bg-red-600 text-white`}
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
          className={`${PILL} bg-zinc-200 text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300`}
          title="Probabilité d'exploitation dans les 30 jours, selon EPSS"
        >
          EPSS {decimal.format(epss * 100)} %
        </span>
      )}
    </>
  );
}
