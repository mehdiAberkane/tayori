import { useEffect, useState } from "react";
import { errorMessage } from "../services/sources";
import {
  confirmSync,
  getSyncStatus,
  pickSyncFolder,
  stopSync,
  syncNow,
  type SyncPreview,
  type SyncStatus,
} from "../services/sync";
import { plural } from "../services/transfer";
import { formatDate } from "../utils/format";

interface Props {
  /** Sources ou catégories reçues : tout recharger. */
  onChanged: () => void;
}

const button =
  "rounded border border-field px-3 py-1 text-sm hover:bg-hover disabled:opacity-50";

/** Synchronisation entre ordinateurs par un dossier partagé, arrêtée par défaut. */
export function SyncPanel({ onChanged }: Props) {
  const [status, setStatus] = useState<SyncStatus | null>(null);
  const [preview, setPreview] = useState<SyncPreview | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    getSyncStatus()
      .then((s) => {
        if (!cancelled) setStatus(s);
      })
      .catch((err) => {
        if (!cancelled) setError(errorMessage(err));
      });
    return () => {
      cancelled = true;
    };
  }, []);

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  const pick = () => run(async () => setPreview(await pickSyncFolder()));

  const confirm = () =>
    run(async () => {
      setStatus(await confirmSync());
      setPreview(null);
      onChanged();
    });

  const now = () =>
    run(async () => {
      setStatus(await syncNow());
      onChanged();
    });

  const stop = () => run(async () => setStatus(await stopSync()));

  return (
    <div className="space-y-3">
      <h3 className="text-sm font-semibold">
        Synchronisation entre ordinateurs
      </h3>
      <p className="text-xs text-muted">
        Tayori peut partager vos sources, articles lus et gardés, surlignages,
        règles, mots-clés, rappels, produits et réglages généraux entre
        plusieurs ordinateurs par un dossier commun, par exemple dans Google
        Drive. Chaque ordinateur garde ses données et dépose un fichier dans ce
        dossier.
      </p>

      {status?.folder && (
        <div className="space-y-2 text-sm">
          <p className="break-all">Dossier : {status.folder}</p>
          <p className="text-xs text-muted">
            Cet ordinateur : {status.computer}. Dernière synchronisation :{" "}
            {status.lastAt === null ? "jamais" : formatDate(status.lastAt)}.
          </p>
          {status.lastError && (
            <p role="alert" className="text-sm text-danger">
              {status.lastError}
            </p>
          )}
          {status.computers.length === 0 ? (
            <p className="text-xs text-muted">
              Aucun autre ordinateur pour l'instant : choisissez le même dossier
              dans Tayori sur les autres.
            </p>
          ) : (
            <ul
              aria-label="Autres ordinateurs"
              className="list-inside list-disc text-xs text-muted"
            >
              {status.computers.map((c, i) => (
                <li key={i}>
                  {c.name}
                  {c.writtenAt !== null && `, vu le ${formatDate(c.writtenAt)}`}
                  {c.error && <span className="text-danger"> : {c.error}</span>}
                </li>
              ))}
            </ul>
          )}
          <div className="flex flex-wrap gap-2">
            <button
              type="button"
              className={button}
              disabled={busy}
              onClick={now}
            >
              Synchroniser maintenant
            </button>
            <button
              type="button"
              className={button}
              disabled={busy}
              onClick={stop}
            >
              Arrêter la synchronisation
            </button>
          </div>
          <p className="text-xs text-muted">
            Arrêter ne supprime rien, ni ici ni dans le dossier.
          </p>
        </div>
      )}

      {status && !status.folder && !preview && (
        <button type="button" className={button} disabled={busy} onClick={pick}>
          Choisir un dossier partagé…
        </button>
      )}

      {error && (
        <p role="alert" className="text-sm text-danger">
          {error}
        </p>
      )}

      {preview && (
        <div
          className="space-y-2 rounded-md border border-line p-3"
          aria-label="Aperçu de la synchronisation"
          role="region"
        >
          <p className="text-sm break-all">Dossier : {preview.folder}</p>
          <ul className="list-inside list-disc text-xs text-muted">
            <li>
              {preview.computers.length === 0
                ? "Aucun autre ordinateur dans ce dossier"
                : `Déjà dans ce dossier : ${preview.computers.join(", ")}`}
            </li>
            <li>
              À recevoir :{" "}
              {plural(preview.sourcesReceived, "source", "sources")},{" "}
              {plural(preview.categoriesReceived, "catégorie", "catégories")}
            </li>
            <li>
              À partager : {plural(preview.sourcesSent, "source", "sources")}
            </li>
          </ul>
          <p className="text-xs text-muted">
            Rien n'est supprimé à l'activation, et une copie de la base est
            faite avant. Une source présente des deux côtés prend le titre et
            les options du dossier, et un article lu ou gardé d'un côté l'est
            des deux. Les réglages généraux du dossier remplacent ceux d'ici. Le
            thème, l'image de fond et les clés restent propres à chaque
            ordinateur. Ensuite, une source supprimée sur un ordinateur l'est
            sur tous, avec ses articles.
          </p>
          <p className="text-sm text-warn">
            Vos sources, vos lectures, vos articles gardés, vos notes et la
            liste de vos produits seront lisibles par le service qui héberge ce
            dossier et par toute personne qui y a accès. L'adresse d'un flux
            privé peut contenir un code d'accès.
          </p>
          <div className="flex gap-2">
            <button
              type="button"
              onClick={confirm}
              disabled={busy}
              className="rounded bg-accent px-3 py-1 text-sm text-on-accent disabled:opacity-50"
            >
              Activer la synchronisation
            </button>
            <button
              type="button"
              onClick={() => setPreview(null)}
              disabled={busy}
              className="rounded px-3 py-1 text-sm text-muted"
            >
              Annuler
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
