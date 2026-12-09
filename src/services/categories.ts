import { invoke } from "@tauri-apps/api/core";

export interface Category {
  id: number;
  name: string;
  /** `#rrggbb`, validée côté Rust. */
  color: string | null;
  /** Les nouveaux articles de ses sources sont notifiés. */
  notify?: boolean;
}

/** Couleurs proposées pour les catégories. */
export const CATEGORY_COLORS = [
  "#3a86ff",
  "#8338ec",
  "#ff006e",
  "#fb5607",
  "#ffbe0b",
  "#2a9d8f",
  "#6b7280",
] as const;

export function listCategories(): Promise<Category[]> {
  return invoke<Category[]>("list_categories");
}

export function createCategory(name: string, color: string | null): Promise<Category> {
  return invoke<Category>("create_category", { name, color });
}

export function renameCategory(id: number, name: string): Promise<boolean> {
  return invoke<boolean>("rename_category", { id, name });
}

export function setCategoryColor(id: number, color: string | null): Promise<boolean> {
  return invoke<boolean>("set_category_color", { id, color });
}

/** Supprime la catégorie ; ses sources passent « Sans catégorie ». */
export function deleteCategory(id: number): Promise<boolean> {
  return invoke<boolean>("delete_category", { id });
}

export function setSourceCategory(sourceId: number, categoryId: number | null): Promise<boolean> {
  return invoke<boolean>("set_source_category", { sourceId, categoryId });
}

/** Couleur sûre à mettre dans un style : `#rrggbb` ou rien. */
export function safeColor(color: string | null | undefined): string | undefined {
  return color && /^#[0-9a-fA-F]{6}$/.test(color) ? color : undefined;
}

/**
 * Non lus par catégorie, calculés depuis les non lus par source : la clé `null`
 * regroupe les sources sans catégorie.
 */
export function unreadByCategory(
  sources: { id: number; categoryId: number | null }[],
  unreadBySource: Map<number, number>,
): Map<number | null, number> {
  const result = new Map<number | null, number>();
  for (const source of sources) {
    const n = unreadBySource.get(source.id) ?? 0;
    result.set(source.categoryId, (result.get(source.categoryId) ?? 0) + n);
  }
  return result;
}
