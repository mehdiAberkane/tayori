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
  /** Intervalle d'actualisation propre à la source, en minutes. */
  refreshIntervalMinutes: number | null;
  /** Échecs d'affilée ; remis à zéro au premier succès. */
  consecutiveFailures: number;
  /** « feed » : flux ; « page » : page web suivie (feedUrl est alors la page) ; « vuln » : base de vulnérabilités. */
  kind: "feed" | "page" | "vuln";
  /** Sélecteur CSS des liens d'articles d'une page suivie. */
  linkSelector: string | null;
  /** Les nouveaux articles de la source sont notifiés. */
  notify?: boolean;
  /** Adresse vers laquelle le site renvoie pour de bon, à adopter. */
  movedTo?: string | null;
  /** Les articles de la source sont chargés en entier dès leur ouverture. */
  loadFull?: boolean;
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

export function addSource(
  preview: FeedPreview,
  title: string,
  categoryId: number | null = null,
): Promise<Source> {
  return invoke<Source>("add_source", {
    feedUrl: preview.feedUrl,
    title,
    siteUrl: preview.siteUrl,
    categoryId,
    linkSelector: null,
  });
}

/** Lien d'article trouvé sur une page suivie (texte brut, adresse http(s)). */
export interface PageLink {
  url: string;
  title: string;
}

/** Aperçu d'une page à suivre, avant de l'ajouter. */
export interface PagePreview {
  /** Adresse finale de la page, après redirections. */
  pageUrl: string;
  title: string;
  /** Les premiers liens trouvés, dans l'ordre de la page. */
  links: PageLink[];
  /** Nombre total de liens trouvés. */
  total: number;
}

/** Liens trouvés sur une page avec un sélecteur CSS. Le réseau se fait côté Rust. */
export function previewPage(url: string, selector: string): Promise<PagePreview> {
  return invoke<PagePreview>("preview_page", { url, selector });
}

/** Suit une page : un article par nouveau lien trouvé avec le sélecteur. */
export function addPage(
  preview: PagePreview,
  selector: string,
  title: string,
  categoryId: number | null = null,
): Promise<Source> {
  return invoke<Source>("add_source", {
    feedUrl: preview.pageUrl,
    title,
    siteUrl: preview.pageUrl,
    categoryId,
    linkSelector: selector,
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

/** Résultat de l'actualisation d'une source. */
export type SourceOutcome =
  | { status: "updated"; newArticles: number }
  | { status: "notModified" }
  | { status: "postponed"; until: number }
  | { status: "failed"; error: string }
  | { status: "missing" };

export type SourceReport = { sourceId: number } & SourceOutcome;

export interface RefreshReport {
  sources: SourceReport[];
  newArticles: number;
  failed: number;
}

/** Actualise toutes les sources (côté Rust, quelques-unes à la fois). */
export function refreshAllSources(): Promise<RefreshReport> {
  return invoke<RefreshReport>("refresh_all_sources");
}

export function refreshSource(id: number): Promise<SourceReport> {
  return invoke<SourceReport>("refresh_source", { id });
}

/** Phrase courte qui résume une actualisation. */
export function describeRefresh(report: RefreshReport): string {
  const n = report.newArticles;
  const articles = n === 0 ? "aucun nouvel article" : n === 1 ? "1 nouvel article" : `${n} nouveaux articles`;
  if (report.failed === 0) return `Actualisé : ${articles}.`;
  const errors = report.failed === 1 ? "1 source en erreur" : `${report.failed} sources en erreur`;
  return `Actualisé : ${articles}, ${errors}.`;
}

/** Message lisible d'une erreur renvoyée par une commande. */
export function errorMessage(err: unknown): string {
  if (typeof err === "string") return err;
  if (err instanceof Error) return err.message;
  return "erreur inattendue";
}

/** Charge en entier, dès leur ouverture, les articles de la source. */
export function setSourceLoadFull(id: number, load: boolean): Promise<boolean> {
  return invoke<boolean>("set_source_load_full", { id, load });
}
