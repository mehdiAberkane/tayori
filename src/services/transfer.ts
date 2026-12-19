import { invoke } from "@tauri-apps/api/core";

/**
 * Import, export et sauvegarde. Les fenêtres « Ouvrir » / « Enregistrer » sont
 * ouvertes par Rust, qui lit et écrit les fichiers : la fenêtre ne voit qu'un
 * aperçu et ne transmet jamais le contenu d'un fichier.
 */

export type ImportStatus =
  | { status: "new" }
  | { status: "existing" }
  | { status: "duplicate" }
  | { status: "invalid"; reason: string };

export type ImportItem = {
  feedUrl: string;
  title: string;
  category: string | null;
} & ImportStatus;

export interface ImportPreview {
  items: ImportItem[];
  newSources: number;
  existing: number;
  invalid: number;
  newCategories: string[];
}

export interface ImportResult {
  added: number;
  categoriesCreated: number;
}

export interface RestorePreview {
  exportedAt: number;
  newSources: number;
  existingSources: number;
  invalidSources: number;
  newCategories: number;
  readArticles: number;
  keptArticles: number;
  /** Articles au-delà de 2 000 pour leur source : pas restaurés. */
  articlesLeftOut: number;
}

export interface RestoreResult {
  sourcesAdded: number;
  categoriesCreated: number;
  articlesRestored: number;
}

/** Choisit un fichier OPML ; `null` si la fenêtre est annulée. Rien n'est importé. */
export function pickOpml(): Promise<ImportPreview | null> {
  return invoke<ImportPreview | null>("pick_opml");
}

export function confirmOpmlImport(): Promise<ImportResult> {
  return invoke<ImportResult>("confirm_opml_import");
}

/** Choisit une sauvegarde ; `null` si annulé. Rien n'est restauré. */
export function pickBackup(): Promise<RestorePreview | null> {
  return invoke<RestorePreview | null>("pick_backup");
}

export function confirmRestore(): Promise<RestoreResult> {
  return invoke<RestoreResult>("confirm_restore");
}

export function cancelPending(): Promise<void> {
  return invoke<void>("cancel_pending");
}

/** `false` si la fenêtre « Enregistrer » est annulée. */
export function exportOpml(): Promise<boolean> {
  return invoke<boolean>("export_opml");
}

/**
 * `null` si la fenêtre « Enregistrer » est annulée ; sinon le nombre d'articles
 * gardés écrits sans leur contenu, faute de place dans le fichier.
 */
export function exportBackup(): Promise<number | null> {
  return invoke<number | null>("export_backup");
}

export function plural(n: number, one: string, many: string): string {
  return `${n} ${n > 1 ? many : one}`;
}
