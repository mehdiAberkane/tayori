import { invoke } from "@tauri-apps/api/core";
import type { Category } from "./categories";
import type { Source } from "./sources";
import { SEVERITY_LABELS, type Severity } from "./vulns";

/** Règle de tri : si toutes ses conditions sont vraies, alors ses actions. */
export interface RuleDraft {
  sourceId: number | null;
  categoryId: number | null;
  word: string | null;
  wholeWord: boolean;
  /** Cette sévérité ou une plus haute. */
  minSeverity: Severity | null;
  markRead: boolean;
  keep: boolean;
  notify: boolean;
}

export interface Rule extends RuleDraft {
  id: number;
}

export function listRules(): Promise<Rule[]> {
  return invoke<Rule[]>("list_rules");
}

/** Ajoute une règle ; renvoie la liste à jour. */
export function addRule(rule: RuleDraft): Promise<Rule[]> {
  return invoke<Rule[]>("add_rule", { rule });
}

export function deleteRule(id: number): Promise<Rule[]> {
  return invoke<Rule[]>("delete_rule", { id });
}

/** « Si source « X » et mot « Y » → garder et notifier ». */
export function describeRule(rule: RuleDraft, sources: Source[], categories: Category[]): string {
  const conditions: string[] = [];
  if (rule.sourceId !== null) {
    const source = sources.find((s) => s.id === rule.sourceId);
    conditions.push(`source « ${source?.title ?? "?"} »`);
  }
  if (rule.categoryId !== null) {
    const category = categories.find((c) => c.id === rule.categoryId);
    conditions.push(`catégorie « ${category?.name ?? "?"} »`);
  }
  if (rule.word !== null) {
    conditions.push(`${rule.wholeWord ? "mot entier" : "mot"} « ${rule.word} »`);
  }
  if (rule.minSeverity !== null) {
    const label = SEVERITY_LABELS[rule.minSeverity].toLowerCase();
    conditions.push(`sévérité ${label}${rule.minSeverity === "critical" ? "" : " ou plus"}`);
  }
  const actions = [
    rule.keep && "garder",
    rule.markRead && "marquer lu",
    rule.notify && "notifier",
  ].filter(Boolean);
  return `Si ${conditions.join(" et ")} → ${actions.join(" et ")}`;
}
