import { useEffect, useState, type FormEvent } from "react";
import { errorMessage } from "../services/sources";
import {
  deleteClaudeKey,
  getAiSettings,
  listOllamaModels,
  setClaudeKey,
  updateAiSettings,
  type AiProvider,
  type AiSettings,
} from "../services/summary";

const FIELD = "rounded border border-zinc-300 bg-transparent px-2 py-1 dark:border-zinc-700";

/** Réglages des résumés : qui les écrit, et ce qui sort alors du PC. */
export function AiPanel() {
  const [settings, setSettings] = useState<AiSettings | null>(null);
  const [models, setModels] = useState<string[] | null>(null);
  const [key, setKey] = useState("");
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    getAiSettings()
      .then(setSettings)
      .catch((err) => setError(errorMessage(err)));
  }, []);

  const provider = settings?.provider;
  useEffect(() => {
    if (provider !== "ollama") return;
    let cancelled = false;
    listOllamaModels()
      .then((found) => {
        if (!cancelled) setModels(found);
      })
      .catch((err) => {
        if (!cancelled) setError(errorMessage(err));
      });
    return () => {
      cancelled = true;
    };
  }, [provider]);

  async function apply(change: Promise<AiSettings>): Promise<boolean> {
    setError(null);
    try {
      setSettings(await change);
      return true;
    } catch (err) {
      setError(errorMessage(err));
      return false;
    }
  }

  async function saveKey(e: FormEvent) {
    e.preventDefault();
    // La clé ne reste pas dans la fenêtre une fois rangée.
    if (await apply(setClaudeKey(key))) setKey("");
  }

  return (
    <section className="space-y-3" aria-label="Résumés">
      <h3 className="text-sm font-semibold">Résumés</h3>
      {error && (
        <p role="alert" className="text-sm text-red-600 dark:text-red-400">
          {error}
        </p>
      )}
      {settings && (
        <>
          <label className="flex items-center justify-between gap-4 text-sm">
            Résumer les articles avec
            <select
              value={settings.provider}
              onChange={(e) =>
                void apply(updateAiSettings(e.target.value as AiProvider, settings.ollamaModel))
              }
              className={FIELD}
            >
              <option value="off">Rien (désactivé)</option>
              <option value="ollama">Ollama, sur ce PC</option>
              <option value="claude">Claude, avec ma clé</option>
            </select>
          </label>

          {settings.provider === "ollama" && (
            <>
              <label className="flex items-center justify-between gap-4 text-sm">
                Modèle
                <select
                  value={settings.ollamaModel}
                  onChange={(e) => void apply(updateAiSettings("ollama", e.target.value))}
                  className={FIELD}
                >
                  <option value="">Choisir un modèle</option>
                  {settings.ollamaModel && !models?.includes(settings.ollamaModel) && (
                    <option value={settings.ollamaModel}>{settings.ollamaModel}</option>
                  )}
                  {models?.map((m) => (
                    <option key={m} value={m}>
                      {m}
                    </option>
                  ))}
                </select>
              </label>
              {models?.length === 0 && (
                <p className="text-xs text-zinc-500">
                  Ollama n'a aucun modèle de texte sur ce PC : installez-en un avec « ollama pull ».
                </p>
              )}
              <p className="text-xs text-zinc-500">
                Rien ne sort de ce PC : Tayori ne parle qu'à Ollama, à l'adresse 127.0.0.1:11434. Les
                modèles « cloud » d'Ollama ne sont pas proposés.
              </p>
            </>
          )}

          {settings.provider === "claude" && (
            <p className="text-xs text-zinc-500">
              Quand vous cliquez sur « Résumer », le titre et le texte de cet article partent chez
              Anthropic, avec votre clé. « Résumer la journée » envoie le titre et le début de 20
              articles au plus par catégorie. Chaque résumé est payant, sur votre compte.
            </p>
          )}

          {settings.hasClaudeKey ? (
            <div className="flex items-center justify-between gap-4 text-sm">
              <span>Clé Claude : enregistrée dans le coffre du système.</span>
              <button
                type="button"
                onClick={() => void apply(deleteClaudeKey())}
                className="text-xs text-red-600 hover:underline dark:text-red-400"
              >
                Supprimer la clé
              </button>
            </div>
          ) : (
            settings.provider === "claude" && (
              <form onSubmit={saveKey} className="space-y-1">
                <div className="flex items-center justify-between gap-4 text-sm">
                  <label htmlFor="claude-key">Clé d'API Claude</label>
                  <span className="flex gap-2">
                    <input
                      id="claude-key"
                      type="password"
                      autoComplete="off"
                      spellCheck={false}
                      value={key}
                      onChange={(e) => setKey(e.target.value)}
                      className={FIELD}
                    />
                    <button
                      type="submit"
                      disabled={!key.trim()}
                      className="rounded border border-zinc-300 px-2 py-1 text-xs disabled:opacity-50 dark:border-zinc-700"
                    >
                      Enregistrer la clé
                    </button>
                  </span>
                </div>
                <p className="text-xs text-zinc-500">
                  Elle est rangée dans le coffre du système, jamais dans la base ni dans la
                  sauvegarde.
                </p>
              </form>
            )
          )}
        </>
      )}
    </section>
  );
}
