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
}

/** Article pour le lecteur ; il est marqué lu. */
export function readArticle(id: number): Promise<ArticleView> {
  return invoke<ArticleView>("read_article", { id });
}

/** Va chercher la page de l'article et le rend en entier, à la place de l'extrait du flux. */
export function loadFullArticle(id: number): Promise<ArticleView> {
  return invoke<ArticleView>("load_full_article", { id });
}

/**
 * La n-ième image de l'article ouvert, chargée par Rust, en adresse `data:`.
 * `requested` : l'utilisateur a demandé les images de cet article.
 */
export function loadArticleImage(
  articleId: number,
  index: number,
  requested: boolean,
): Promise<string> {
  return invoke<string>("load_article_image", { articleId, index, requested });
}

/** Ouvre le n-ième lien de l'article dans le navigateur du système. */
export function openArticleLink(articleId: number, index: number): Promise<void> {
  return invoke<void>("open_article_link", { articleId, index });
}
