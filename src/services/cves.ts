import { invoke } from "@tauri-apps/api/core";
import type { Article } from "./articles";
import type { Severity } from "./vulns";

/** Un produit touché, tel qu'un avis le décrit. */
export interface AffectedProduct {
  ecosystem: string;
  name: string;
  range: string;
}

/** Tout ce que Tayori sait d'une CVE (TAY-67). */
export interface CveSheet {
  cve: string;
  /** Au catalogue KEV de la CISA. */
  exploited: boolean;
  /** Les articles qui la citent, du plus ancien au plus récent. */
  articles: Article[];
  severity: Severity | null;
  cvss: number | null;
  epss: number | null;
  products: AffectedProduct[];
}

export function cveSheet(cve: string): Promise<CveSheet> {
  return invoke<CveSheet>("cve_sheet", { cve });
}
