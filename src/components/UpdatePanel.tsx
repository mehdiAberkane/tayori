import { useEffect, useState } from "react";
import { errorMessage } from "../services/sources";
import {
  checkUpdate,
  installUpdate,
  type UpdateInfo,
} from "../services/update";

interface Props {
  /**
   * Recherche automatique au lancement : rien n'est affiché tant qu'aucune
   * version n'est trouvée, et une erreur reste silencieuse.
   */
  auto?: boolean;
}

/** Propose la nouvelle version avec ses notes, puis l'installe à la demande. */
export function UpdatePanel({ auto = false }: Props) {
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const [checking, setChecking] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [status, setStatus] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [dismissed, setDismissed] = useState(false);

  useEffect(() => {
    if (!auto) return;
    let cancelled = false;
    checkUpdate()
      .then((found) => {
        if (!cancelled) setUpdate(found);
      })
      .catch(() => {
        // Hors ligne ou forge injoignable : on réessaiera au prochain lancement.
      });
    return () => {
      cancelled = true;
    };
  }, [auto]);

  async function check() {
    setChecking(true);
    setError(null);
    setStatus(null);
    try {
      const found = await checkUpdate();
      setUpdate(found);
      setDismissed(false);
      if (!found) setStatus("Tayori est à jour.");
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setChecking(false);
    }
  }

  async function install() {
    setInstalling(true);
    setError(null);
    try {
      // En cas de succès, l'application redémarre sur la nouvelle version.
      await installUpdate();
    } catch (err) {
      setError(errorMessage(err));
      setUpdate(null);
    } finally {
      setInstalling(false);
    }
  }

  const offer = update && !dismissed && (
    <div
      role="region"
      aria-label="Mise à jour disponible"
      className="space-y-2 rounded-md border border-sky-200 bg-sky-50 p-3 text-sm dark:border-sky-900 dark:bg-sky-950/40"
    >
      <p className="font-medium">
        Tayori {update.version} est disponible (vous avez la{" "}
        {update.currentVersion}).
      </p>
      {update.notes && (
        <div className="max-h-48 overflow-y-auto whitespace-pre-wrap text-xs text-zinc-600 dark:text-zinc-400">
          {update.notes}
        </div>
      )}
      <div className="flex gap-2">
        <button
          type="button"
          onClick={install}
          disabled={installing}
          className="rounded bg-sky-600 px-3 py-1 text-white disabled:opacity-50"
        >
          {installing ? "Installation…" : "Installer et redémarrer"}
        </button>
        <button
          type="button"
          onClick={() => setDismissed(true)}
          disabled={installing}
          className="rounded px-3 py-1 text-zinc-500"
        >
          Plus tard
        </button>
      </div>
    </div>
  );

  if (auto) {
    return (
      <>
        {offer}
        {error && (
          <p role="alert" className="text-xs text-red-600 dark:text-red-400">
            {error}
          </p>
        )}
      </>
    );
  }

  return (
    <div className="space-y-2">
      <h3 className="text-sm font-semibold">Mises à jour</h3>
      <button
        type="button"
        onClick={check}
        disabled={checking || installing}
        className="rounded border border-zinc-300 px-3 py-1 text-sm hover:bg-zinc-100 disabled:opacity-50 dark:border-zinc-700 dark:hover:bg-zinc-900"
      >
        {checking ? "Recherche…" : "Rechercher une mise à jour"}
      </button>
      <p className="text-xs text-zinc-500">
        Une mise à jour n'est installée que si sa signature correspond à la clé
        de Tayori.
      </p>
      {error && (
        <p role="alert" className="text-sm text-red-600 dark:text-red-400">
          {error}
        </p>
      )}
      <p role="status" className="text-xs text-emerald-600">
        {status ?? ""}
      </p>
      {offer}
    </div>
  );
}
