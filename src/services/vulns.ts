import { invoke } from "@tauri-apps/api/core";
import type { Source } from "./sources";

export type Severity = "low" | "medium" | "high" | "critical";

/** Base de vulnérabilités à suivre ; l'adresse est construite côté Rust. */
export type VulnProvider =
  | { kind: "kev" }
  | { kind: "github"; ecosystem: string }
  | { kind: "nvd"; keyword: string }
  | { kind: "certfrAvis" }
  | { kind: "certfrAlertes" };

/** Écosystèmes proposés : la même liste que côté Rust (`ECOSYSTEMS`). */
export const ECOSYSTEMS = [
  { id: "npm", label: "npm" },
  { id: "pip", label: "Python (pip)" },
  { id: "go", label: "Go" },
  { id: "rust", label: "Rust" },
  { id: "composer", label: "PHP (Composer)" },
  { id: "maven", label: "Java (Maven)" },
  { id: "nuget", label: ".NET (NuGet)" },
  { id: "rubygems", label: "Ruby" },
  { id: "actions", label: "GitHub Actions" },
] as const;

export const SEVERITY_LABELS: Record<Severity, string> = {
  low: "Faible",
  medium: "Moyenne",
  high: "Élevée",
  critical: "Critique",
};

export function addVulnSource(
  provider: VulnProvider,
  categoryId: number | null = null,
): Promise<Source> {
  return invoke<Source>("add_vuln_source", { provider, categoryId });
}

/** La source parle de vulnérabilités : le filtre « Exploitées » a un sens. */
export function isVulnSource(source: Source): boolean {
  return source.kind === "vuln" || source.feedUrl.startsWith("https://cert.cyber.gouv.fr/");
}
