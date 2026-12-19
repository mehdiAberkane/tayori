import { useState } from "react";
import { errorMessage } from "../services/sources";
import {
  cancelPending,
  confirmOpmlImport,
  confirmRestore,
  exportBackup,
  exportOpml,
  pickBackup,
  pickOpml,
  plural,
  type ImportItem,
  type ImportPreview,
  type RestorePreview,
} from "../services/transfer";
import { formatDate } from "../utils/format";

interface Props {
  /** Sources, catégories ou réglages changés : tout recharger. */
  onChanged: () => void;
}

type Pending =
  | { kind: "opml"; preview: ImportPreview }
  | { kind: "backup"; preview: RestorePreview };

const STATUS_LABEL: Record<ImportItem["status"], string> = {
  new: "Nouvelle",
  existing: "Déjà suivie",
  duplicate: "En double",
  invalid: "Refusée",
};

const button =
  "rounded border border-field px-3 py-1 text-sm hover:bg-hover disabled:opacity-50";

/** Import / export OPML et sauvegarde complète, avec aperçu avant d'écrire. */
export function TransferPanel({ onChanged }: Props) {
  const [pending, setPending] = useState<Pending | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState<string | null>(null);

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError(null);
    setStatus(null);
    try {
      await action();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  const importOpml = () =>
    run(async () => {
      const preview = await pickOpml();
      if (preview) setPending({ kind: "opml", preview });
    });

  const restore = () =>
    run(async () => {
      const preview = await pickBackup();
      if (preview) setPending({ kind: "backup", preview });
    });

  const confirm = () =>
    run(async () => {
      if (pending?.kind === "opml") {
        const r = await confirmOpmlImport();
        setStatus(
          `${plural(r.added, "source ajoutée", "sources ajoutées")}, ${plural(
            r.categoriesCreated,
            "catégorie créée",
            "catégories créées",
          )}.`,
        );
      } else if (pending?.kind === "backup") {
        const r = await confirmRestore();
        setStatus(
          `Sauvegarde restaurée : ${plural(r.sourcesAdded, "source ajoutée", "sources ajoutées")}, ${plural(
            r.articlesRestored,
            "article restauré",
            "articles restaurés",
          )}.`,
        );
      }
      setPending(null);
      onChanged();
    });

  const cancel = () => {
    setPending(null);
    cancelPending().catch(() => {
      // Rien d'écrit de toute façon : l'import en attente sera remplacé au prochain choix.
    });
  };

  const saveOpml = () =>
    run(async () => {
      if (await exportOpml()) setStatus("Sources exportées en OPML.");
    });

  const saveBackup = () =>
    run(async () => {
      const leftOut = await exportBackup();
      if (leftOut === null) return;
      setStatus(
        leftOut === 0
          ? "Sauvegarde enregistrée."
          : `Sauvegarde enregistrée, mais trop grosse pour tout contenir : ${plural(
              leftOut,
              "article gardé y est sans son contenu",
              "articles gardés y sont sans leur contenu",
            )}.`,
      );
    });

  return (
    <div className="space-y-3">
      <h3 className="text-sm font-semibold">Import, export et sauvegarde</h3>
      <div className="flex flex-wrap gap-2">
        <button
          type="button"
          className={button}
          disabled={busy || pending !== null}
          onClick={importOpml}
        >
          Importer un OPML…
        </button>
        <button
          type="button"
          className={button}
          disabled={busy}
          onClick={saveOpml}
        >
          Exporter en OPML…
        </button>
        <button
          type="button"
          className={button}
          disabled={busy}
          onClick={saveBackup}
        >
          Sauvegarder…
        </button>
        <button
          type="button"
          className={button}
          disabled={busy || pending !== null}
          onClick={restore}
        >
          Restaurer une sauvegarde…
        </button>
      </div>
      <p className="text-xs text-muted">
        La sauvegarde contient les sources, catégories, réglages, l'état lu /
        gardé des articles et le contenu de ceux gardés « à lire plus tard ».
        Restaurer fusionne avec l'existant : rien n'est supprimé.
      </p>

      {error && (
        <p role="alert" className="text-sm text-danger">
          {error}
        </p>
      )}
      <p role="status" className="text-xs text-ok">
        {status ?? ""}
      </p>

      {pending?.kind === "opml" && (
        <div
          className="space-y-2 rounded-md border border-line p-3"
          aria-label="Aperçu de l'import"
          role="region"
        >
          <p className="text-sm">
            {plural(
              pending.preview.newSources,
              "nouvelle source",
              "nouvelles sources",
            )}
            , {plural(pending.preview.existing, "déjà suivie", "déjà suivies")},{" "}
            {plural(pending.preview.invalid, "refusée", "refusées")}.
          </p>
          {pending.preview.newCategories.length > 0 && (
            <p className="text-xs text-muted">
              Catégories créées : {pending.preview.newCategories.join(", ")}
            </p>
          )}
          <ul className="max-h-64 space-y-0.5 overflow-y-auto text-xs">
            {pending.preview.items.map((item, i) => (
              <li key={i} className="flex gap-2" data-status={item.status}>
                <span
                  className={`w-20 shrink-0 ${
                    item.status === "new"
                      ? "text-ok"
                      : item.status === "invalid"
                        ? "text-danger"
                        : "text-muted"
                  }`}
                >
                  {STATUS_LABEL[item.status]}
                </span>
                <span className="min-w-0 flex-1 truncate" title={item.feedUrl}>
                  {item.title || item.feedUrl}
                  {item.category ? ` · ${item.category}` : ""}
                  {item.status === "invalid" ? ` — ${item.reason}` : ""}
                </span>
              </li>
            ))}
          </ul>
          <Actions
            busy={busy}
            disabled={pending.preview.newSources === 0}
            confirmLabel={`Importer ${plural(pending.preview.newSources, "source", "sources")}`}
            onConfirm={confirm}
            onCancel={cancel}
          />
        </div>
      )}

      {pending?.kind === "backup" && (
        <div
          className="space-y-2 rounded-md border border-line p-3"
          aria-label="Aperçu de la restauration"
          role="region"
        >
          <p className="text-sm">
            Sauvegarde du {formatDate(pending.preview.exportedAt)}
          </p>
          <ul className="list-inside list-disc text-xs text-muted">
            <li>
              {plural(
                pending.preview.newSources,
                "nouvelle source",
                "nouvelles sources",
              )}
              ,{" "}
              {plural(
                pending.preview.existingSources,
                "déjà suivie",
                "déjà suivies",
              )}
              {pending.preview.invalidSources > 0 &&
                `, ${plural(pending.preview.invalidSources, "refusée", "refusées")}`}
            </li>
            <li>
              {plural(
                pending.preview.newCategories,
                "nouvelle catégorie",
                "nouvelles catégories",
              )}
            </li>
            <li>
              {plural(
                pending.preview.readArticles,
                "article lu",
                "articles lus",
              )}
              ,{" "}
              {plural(
                pending.preview.keptArticles,
                "article gardé",
                "articles gardés",
              )}
            </li>
            {pending.preview.articlesLeftOut > 0 && (
              <li>
                {plural(
                  pending.preview.articlesLeftOut,
                  "article laissé de côté",
                  "articles laissés de côté",
                )}{" "}
                : 2 000 au plus par source, les gardés d’abord.
              </li>
            )}
            <li>
              Les réglages de la sauvegarde remplacent les réglages actuels.
            </li>
          </ul>
          <Actions
            busy={busy}
            confirmLabel="Restaurer"
            onConfirm={confirm}
            onCancel={cancel}
          />
        </div>
      )}
    </div>
  );
}

function Actions({
  busy,
  disabled = false,
  confirmLabel,
  onConfirm,
  onCancel,
}: {
  busy: boolean;
  disabled?: boolean;
  confirmLabel: string;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  return (
    <div className="flex gap-2">
      <button
        type="button"
        onClick={onConfirm}
        disabled={busy || disabled}
        className="rounded bg-accent px-3 py-1 text-sm text-on-accent disabled:opacity-50"
      >
        {confirmLabel}
      </button>
      <button
        type="button"
        onClick={onCancel}
        disabled={busy}
        className="rounded px-3 py-1 text-sm text-muted"
      >
        Annuler
      </button>
    </div>
  );
}
