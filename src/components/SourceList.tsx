import { useState, type FormEvent } from "react";
import {
  deleteSource,
  errorMessage,
  refreshSource,
  renameSource,
  setSourceLoadFull,
  type Source,
} from "../services/sources";
import { formatRelative, hostOf, INSECURE_NOTE, isInsecure } from "../utils/format";
import { FLAG_AFTER_FAILURES } from "../services/settings";
import { RowActionsButton, RowActionsPanel } from "./RowActions";
import { setSourceCategory, type Category } from "../services/categories";

interface Props {
  sources: Source[];
  onChanged: () => void;
  /** Source affichée dans le fil. */
  selectedId?: number | null;
  onSelect?: (id: number) => void;
  /** Non lus par source. */
  unread?: Map<number, number>;
  /** Catégories proposées dans le menu « Catégorie » de chaque source. */
  categories?: Category[];
  /** Texte quand la liste est vide. */
  emptyText?: string;
}

/** Type des données glissées : l'identifiant d'une source. */
export const SOURCE_DRAG_TYPE = "application/x-tayori-source";

/** Colonne de gauche : les sources suivies, à renommer ou supprimer. */
export function SourceList({
  sources,
  onChanged,
  selectedId = null,
  onSelect,
  unread,
  categories,
  emptyText = "Aucune source pour l'instant.",
}: Props) {
  const [editing, setEditing] = useState<number | null>(null);
  const [draft, setDraft] = useState("");
  const [confirming, setConfirming] = useState<number | null>(null);
  /** Source dont les actions sont ouvertes. */
  const [acting, setActing] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState<number | null>(null);

  async function refreshOne(id: number) {
    setRefreshing(id);
    setError(null);
    try {
      await refreshSource(id);
      onChanged();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setRefreshing(null);
    }
  }

  function startRename(source: Source) {
    setActing(null);
    setConfirming(null);
    setEditing(source.id);
    setDraft(source.title);
    setError(null);
  }

  async function saveRename(event: FormEvent, id: number) {
    event.preventDefault();
    try {
      await renameSource(id, draft);
      setEditing(null);
      onChanged();
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  async function moveTo(sourceId: number, categoryId: number | null) {
    try {
      await setSourceCategory(sourceId, categoryId);
      setActing(null);
      onChanged();
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  async function toggleLoadFull(source: Source) {
    setError(null);
    try {
      await setSourceLoadFull(source.id, !source.loadFull);
      onChanged();
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  async function confirmDelete(id: number) {
    try {
      await deleteSource(id);
      setConfirming(null);
      onChanged();
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  if (sources.length === 0) {
    return <p className="px-4 py-2 text-sm text-muted">{emptyText}</p>;
  }

  return (
    <div className="p-2">
      {error && (
        <p role="alert" className="px-2 pb-2 text-sm text-danger">
          {error}
        </p>
      )}
      <ul className="space-y-1">
        {sources.map((source) => (
          <li
            key={source.id}
            draggable={categories !== undefined}
            onDragStart={(e) => {
              e.dataTransfer.setData(SOURCE_DRAG_TYPE, String(source.id));
              e.dataTransfer.effectAllowed = "move";
            }}
            className={`rounded-md px-2 py-1.5 hover:bg-hover ${
              selectedId === source.id ? "bg-soft" : ""
            }`}
          >
            {editing === source.id ? (
              <form onSubmit={(e) => saveRename(e, source.id)} className="flex gap-1">
                <label htmlFor={`rename-${source.id}`} className="sr-only">
                  Nouveau nom
                </label>
                <input
                  id={`rename-${source.id}`}
                  autoFocus
                  value={draft}
                  maxLength={200}
                  onChange={(e) => setDraft(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Escape") setEditing(null);
                  }}
                  className="min-w-0 flex-1 rounded border border-field bg-panel px-2 py-0.5 text-sm"
                />
                <button type="submit" className="text-xs text-link">
                  OK
                </button>
              </form>
            ) : confirming === source.id ? (
              <div className="space-y-1 text-sm">
                <p>Supprimer « {source.title} » et tous ses articles ?</p>
                <div className="flex gap-2">
                  <button
                    type="button"
                    onClick={() => confirmDelete(source.id)}
                    className="rounded bg-danger px-2 py-0.5 text-xs text-page"
                  >
                    Confirmer la suppression
                  </button>
                  <button
                    type="button"
                    onClick={() => setConfirming(null)}
                    className="rounded px-2 py-0.5 text-xs text-muted"
                  >
                    Annuler
                  </button>
                </div>
              </div>
            ) : (
              <>
                <div className="flex items-start gap-1">
                  <button
                    type="button"
                    onClick={() => onSelect?.(source.id)}
                    aria-current={selectedId === source.id ? "true" : undefined}
                    className="min-w-0 flex-1 text-left"
                  >
                    <p className="flex items-baseline justify-between gap-2 text-sm">
                      <span className="truncate" title={source.title}>
                        {source.title}
                      </span>
                      {(unread?.get(source.id) ?? 0) > 0 && (
                        <span
                          className="shrink-0 text-xs tabular-nums text-link"
                          aria-label={`${unread?.get(source.id)} non lus`}
                        >
                          {unread?.get(source.id)}
                        </span>
                      )}
                    </p>
                    <p className="truncate text-xs text-muted">
                      {source.kind === "page" && "Page suivie · "}
                      {source.kind === "vuln" && "Vulnérabilités · "}
                      {isInsecure(source.feedUrl) && (
                        <span className="text-warn" title={INSECURE_NOTE}>
                          HTTP ·{" "}
                        </span>
                      )}
                      {hostOf(source.feedUrl)}
                    </p>
                    {source.lastError ? (
                      <p
                        className="truncate text-xs text-danger"
                        title={source.lastError}
                      >
                        {(source.consecutiveFailures ?? 0) >= FLAG_AFTER_FAILURES
                          ? `⚠ En échec (${source.consecutiveFailures} tentatives) : `
                          : "Erreur : "}
                        {source.lastError}
                      </p>
                    ) : (
                      source.lastFetchedAt !== null && (
                        <p className="truncate text-xs text-muted">
                          Actualisé {formatRelative(source.lastFetchedAt)}
                        </p>
                      )
                    )}
                  </button>
                  <RowActionsButton
                    id={`source-actions-${source.id}`}
                    name={source.title}
                    open={acting === source.id}
                    onToggle={() => setActing(acting === source.id ? null : source.id)}
                  />
                </div>
                {acting === source.id && (
                  <RowActionsPanel
                    id={`source-actions-${source.id}`}
                    name={source.title}
                    onClose={() => setActing(null)}
                  >
                    {categories && (
                      <select
                        aria-label={`Catégorie de ${source.title}`}
                        value={source.categoryId ?? ""}
                        onChange={(e) =>
                          moveTo(source.id, e.target.value ? Number(e.target.value) : null)
                        }
                        className="w-full min-w-0 rounded bg-transparent"
                      >
                        <option value="">Sans catégorie</option>
                        {categories.map((c) => (
                          <option key={c.id} value={c.id}>
                            {c.name}
                          </option>
                        ))}
                      </select>
                    )}
                    <button
                      type="button"
                      onClick={() => refreshOne(source.id)}
                      disabled={refreshing !== null}
                      aria-label={`Actualiser ${source.title}`}
                      className="hover:text-fg disabled:opacity-50"
                    >
                      {refreshing === source.id ? "…" : "Actualiser"}
                    </button>
                    <button
                      type="button"
                      onClick={() => startRename(source)}
                      aria-label={`Renommer ${source.title}`}
                      className="hover:text-fg"
                    >
                      Renommer
                    </button>
                    {source.kind !== "vuln" && (
                      <button
                        type="button"
                        onClick={() => toggleLoadFull(source)}
                        aria-pressed={source.loadFull ?? false}
                        aria-label={`Articles entiers de ${source.title}`}
                        title="Pour un flux qui ne donne que des extraits : va chercher la page de chaque article que vous ouvrez."
                        className="hover:text-fg"
                      >
                        {source.loadFull ? "✓ Articles entiers" : "Articles entiers"}
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() => {
                        setActing(null);
                        setEditing(null);
                        setConfirming(source.id);
                      }}
                      aria-label={`Supprimer ${source.title}`}
                      className="text-danger hover:text-danger"
                    >
                      Supprimer
                    </button>
                  </RowActionsPanel>
                )}
              </>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}
