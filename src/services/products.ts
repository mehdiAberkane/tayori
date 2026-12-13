import { invoke } from "@tauri-apps/api/core";

export interface Product {
  id: number;
  label: string;
}

/** Projet dont les dépendances viennent d'un SBOM. */
export interface Project {
  id: number;
  name: string;
  importedAt: number;
  packages: number;
}

export interface Watchlist {
  products: Product[];
  projects: Project[];
  /** Un avis qui touche un produit surveillé déclenche une notification. */
  notify: boolean;
  /** Écosystèmes des projets dont les avis GitHub ne sont pas suivis. */
  missingEcosystems: string[];
}

export interface SbomReport {
  name: string;
  packages: number;
  /** Composants qui ne sont pas des paquets reconnus. */
  ignored: number;
}

export function getWatchlist(): Promise<Watchlist> {
  return invoke<Watchlist>("get_watchlist");
}

export function addProduct(name: string): Promise<Watchlist> {
  return invoke<Watchlist>("add_product", { name });
}

export function deleteProduct(id: number): Promise<Watchlist> {
  return invoke<Watchlist>("delete_product", { id });
}

export function deleteProject(id: number): Promise<Watchlist> {
  return invoke<Watchlist>("delete_project", { id });
}

export function setProductsNotify(notify: boolean): Promise<void> {
  return invoke<void>("set_products_notify", { notify });
}

/**
 * Fait choisir un SBOM et surveille ses dépendances : un nouveau projet, ou
 * celles de `projectId` remplacées. `null` si l'utilisateur annule.
 */
export function importSbom(projectId: number | null = null): Promise<SbomReport | null> {
  return invoke<SbomReport | null>("import_sbom", { projectId });
}
