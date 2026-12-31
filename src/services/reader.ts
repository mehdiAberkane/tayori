import type { Highlight } from "./highlights";
import { invoke } from "@tauri-apps/api/core";
import type { Article } from "./articles";
import type { AiProvider } from "./summary";

/** Nœud du contenu nettoyé côté Rust (liste blanche). */
export type ReaderNode =
  | { type: "text"; text: string }
  | { type: "element"; tag: string; children: ReaderNode[] }
  | { type: "link"; index: number; href: string; children: ReaderNode[] }
  | { type: "image"; index: number; alt: string };

export interface ArticleView {
  article: Article;
  content: ReaderNode[];
  /** Réglage général : charger les images sans le demander. */
  loadImages: boolean;
  /** Modèle prêt à résumer l'article ; `null` : pas de bouton « Résumer ». */
  summarizer: AiProvider | null;
  /** Article entier : déjà là, à la demande, ou à charger dès l'ouverture. */
  fullText?: "unavailable" | "available" | "automatic" | "loaded";
  /** Vidéo YouTube : elle se regarde dans le navigateur. */
  video?: boolean;
  /** CVE citées par l'article, pour ouvrir leur fiche. */
  cves?: string[];
  /** Passages surlignés et notes. */
  highlights?: Highlight[];
}

/** Article pour le lecteur ; il est marqué lu. */
export function readArticle(id: number): Promise<ArticleView> {
  return invoke<ArticleView>("read_article", { id });
}

/** Va chercher la page de l'article et le rend en entier, à la place de l'extrait du flux. */
export function loadFullArticle(id: number): Promise<ArticleView> {
  return invoke<ArticleView>("load_full_article", { id });
}

/** Types d'image que Rust reconnaît et laisse passer. */
const IMAGE_TYPES = new Set([
  "image/png",
  "image/jpeg",
  "image/gif",
  "image/webp",
  "image/avif",
]);

/**
 * Image rendue par Rust en binaire : la longueur de son type (un octet), son
 * type, puis ses octets. `null` si ce n'est pas une image reconnue.
 */
export function imageBlob(data: ArrayBuffer): Blob | null {
  const bytes = new Uint8Array(data);
  if (bytes.length < 2) return null;
  const length = bytes[0];
  const type = new TextDecoder().decode(bytes.subarray(1, 1 + length));
  if (!IMAGE_TYPES.has(type) || bytes.length <= 1 + length) return null;
  return new Blob([bytes.subarray(1 + length)], { type });
}

/**
 * La n-ième image de l'article ouvert, chargée par Rust, en binaire : elle
 * s'affiche par une adresse `blob:`, sans chaîne base64 en mémoire (TAY-59).
 * `requested` : l'utilisateur a demandé les images de cet article.
 */
export async function loadArticleImage(
  articleId: number,
  index: number,
  requested: boolean,
): Promise<Blob | null> {
  const data = await invoke<ArrayBuffer>("load_article_image", {
    articleId,
    index,
    requested,
  });
  return data instanceof ArrayBuffer ? imageBlob(data) : null;
}

/** Ouvre le n-ième lien de l'article dans le navigateur du système. */
export function openArticleLink(articleId: number, index: number): Promise<void> {
  return invoke<void>("open_article_link", { articleId, index });
}
