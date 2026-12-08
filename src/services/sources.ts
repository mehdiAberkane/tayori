import { invoke } from "@tauri-apps/api/core";

/** Source suivie, telle que renvoyée par Rust. */
export interface Source {
  id: number;
  feedUrl: string;
  siteUrl: string | null;
  title: string;
  categoryId: number | null;
  lastFetchedAt: number | null;
  lastError: string | null;
  createdAt: number;
}

export interface PreviewItem {
  title: string;
  /** Secondes Unix. */
  publishedAt: number | null;
}

/** Flux trouvé, avant d'être ajouté. */
export interface FeedPreview {
  feedUrl: string;
  title: string;
  siteUrl: string | null;
  items: PreviewItem[];
}

/** Cherche les flux d'une adresse (flux ou site). Le réseau se fait côté Rust. */
export function discoverFeeds(url: string): Promise<FeedPreview[]> {
  return invoke<FeedPreview[]>("discover_feeds", { url });
}

export function addSource(preview: FeedPreview, title: string): Promise<Source> {
  return invoke<Source>("add_source", {
    feedUrl: preview.feedUrl,
    title,
    siteUrl: preview.siteUrl,
  });
}

export function listSources(): Promise<Source[]> {
  return invoke<Source[]>("list_sources");
}

export function renameSource(id: number, title: string): Promise<Source> {
  return invoke<Source>("rename_source", { id, title });
}

export function deleteSource(id: number): Promise<boolean> {
  return invoke<boolean>("delete_source", { id });
}

/** Message lisible d'une erreur renvoyée par une commande. */
export function errorMessage(err: unknown): string {
  if (typeof err === "string") return err;
  if (err instanceof Error) return err.message;
  return "erreur inattendue";
}
