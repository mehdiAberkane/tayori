import { invoke } from "@tauri-apps/api/core";

/** Qui écrit les résumés : personne, un modèle sur ce PC, ou l'API Claude. */
export type AiProvider = "off" | "ollama" | "claude";

export interface AiSettings {
  provider: AiProvider;
  ollamaModel: string;
  /** Une clé est dans le coffre du système ; la clé elle-même ne revient jamais ici. */
  hasClaudeKey: boolean;
}

export interface Summary {
  /** Texte brut : il vient d'un modèle qui a lu un article non fiable. */
  text: string;
  /** Seul le début de l'article a été lu. */
  truncated: boolean;
  provider: AiProvider;
}

export function getAiSettings(): Promise<AiSettings> {
  return invoke<AiSettings>("get_ai_settings");
}

export function updateAiSettings(provider: AiProvider, ollamaModel: string): Promise<AiSettings> {
  return invoke<AiSettings>("update_ai_settings", { provider, ollamaModel });
}

/** Modèles d'Ollama installés sur ce PC (les modèles « cloud » sont écartés). */
export function listOllamaModels(): Promise<string[]> {
  return invoke<string[]>("list_ollama_models");
}

/** Range la clé dans le coffre du système. */
export function setClaudeKey(key: string): Promise<AiSettings> {
  return invoke<AiSettings>("set_claude_key", { key });
}

export function deleteClaudeKey(): Promise<AiSettings> {
  return invoke<AiSettings>("delete_claude_key");
}

export function summarizeArticle(articleId: number): Promise<Summary> {
  return invoke<Summary>("summarize_article", { articleId });
}

/** Arrête le résumé en cours. */
export function cancelSummary(): Promise<void> {
  return invoke<void>("cancel_summary");
}
