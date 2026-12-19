import { useMemo, useState, type DragEvent, type FormEvent } from "react";
import type { Scope } from "../services/articles";
import {
  CATEGORY_COLORS,
  createCategory,
  deleteCategory,
  renameCategory,
  safeColor,
  setCategoryColor,
  setSourceCategory,
  unreadByCategory,
  type Category,
} from "../services/categories";
import { needsAttention } from "../services/health";
import { errorMessage, type Source } from "../services/sources";
import { RowActionsButton, RowActionsPanel } from "./RowActions";
import { SOURCE_DRAG_TYPE, SourceList } from "./SourceList";

export type SidebarPage = "digest" | "agenda" | "health" | "highlights";

const PAGES: [SidebarPage, string][] = [
  ["digest", "Résumé du jour"],
  ["agenda", "Agenda"],
  ["health", "Santé des sources"],
  ["highlights", "Surlignages"],
];

interface Props {
  sources: Source[];
  categories: Category[];
  /** Non lus par source. */
  unread: Map<number, number>;
  total: number;
  /** Articles gardés « à lire plus tard ». */
  kept?: number;
  /** Périmètre affiché, ou `null` quand le formulaire d'ajout est ouvert. */
  selection: Scope | null;
  onSelect: (scope: Scope) => void;
  /** Vue affichée à la place du fil. */
  page?: SidebarPage | null;
  onOpenPage: (page: SidebarPage) => void;
  /** Sources ou catégories modifiées : tout recharger. */
  onChanged: () => void;
}

const COLLAPSED_KEY = "tayori.collapsedCategories";

function loadCollapsed(): Set<string> {
  try {
    const raw: unknown = JSON.parse(
      localStorage.getItem(COLLAPSED_KEY) ?? "[]",
    );
    return new Set(
      Array.isArray(raw) ? raw.filter((x) => typeof x === "string") : [],
    );
  } catch {
    return new Set();
  }
}

function isSelected(selection: Scope | null, scope: Scope): boolean {
  return JSON.stringify(selection) === JSON.stringify(scope);
}

function Count({ n }: { n: number }) {
  if (n <= 0) return null;
  return (
    <span className="shrink-0 text-xs tabular-nums text-link" aria-label={`${n} non lus`}>
      {n}
    </span>
  );
}

/** Colonne de gauche : « Tous », puis les catégories repliables et leurs sources. */
export function Sidebar({
  sources,
  categories,
  unread,
  total,
  kept = 0,
  selection,
  onSelect,
  page = null,
  onOpenPage,
  onChanged,
}: Props) {
  const [collapsed, setCollapsed] = useState<Set<string>>(loadCollapsed);
  const [creating, setCreating] = useState(false);
  const [draft, setDraft] = useState("");
  /** Catégorie dont les actions sont ouvertes. */
  const [acting, setActing] = useState<number | null>(null);
  const [renaming, setRenaming] = useState<number | null>(null);
  const [coloring, setColoring] = useState<number | null>(null);
  const [confirming, setConfirming] = useState<number | null>(null);
  const [dropTarget, setDropTarget] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const byCategory = useMemo(
    () => unreadByCategory(sources, unread),
    [sources, unread],
  );
  const uncategorized = sources.filter(
    (s) =>
      s.categoryId === null || !categories.some((c) => c.id === s.categoryId),
  );

  const troubled = sources.filter(needsAttention).length;

  async function run(action: () => Promise<unknown>, after?: () => void) {
    setError(null);
    try {
      await action();
      after?.();
      onChanged();
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  function toggle(key: string) {
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      try {
        localStorage.setItem(COLLAPSED_KEY, JSON.stringify([...next]));
      } catch {
        // Pas de stockage local : l'état replié n'est simplement pas gardé.
      }
      return next;
    });
  }

  function create(event: FormEvent) {
    event.preventDefault();
    const color = CATEGORY_COLORS[categories.length % CATEGORY_COLORS.length];
    void run(
      () => createCategory(draft, color),
      () => {
        setCreating(false);
        setDraft("");
      },
    );
  }

  function rename(event: FormEvent, id: number) {
    event.preventDefault();
    void run(
      () => renameCategory(id, draft),
      () => setRenaming(null),
    );
  }

  function dropProps(key: string, categoryId: number | null) {
    return {
      onDragOver: (e: DragEvent) => {
        if (!e.dataTransfer.types.includes(SOURCE_DRAG_TYPE)) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = "move";
        setDropTarget(key);
      },
      onDragLeave: () => setDropTarget(null),
      onDrop: (e: DragEvent) => {
        e.preventDefault();
        setDropTarget(null);
        const id = Number(e.dataTransfer.getData(SOURCE_DRAG_TYPE));
        if (Number.isInteger(id) && id > 0) {
          void run(() => setSourceCategory(id, categoryId));
        }
      },
    };
  }

  function group(
    key: string,
    categoryId: number | null,
    label: string,
    members: Source[],
    category?: Category,
  ) {
    const scope: Scope = { kind: "category", id: categoryId };
    const open = !collapsed.has(key);
    const color = safeColor(category?.color);
    return (
      <section
        key={key}
        aria-label={label}
        className={`rounded-md ${dropTarget === key ? "ring-2 ring-accent" : ""}`}
        {...dropProps(key, categoryId)}
      >
        <div
          className={`group flex items-center gap-1 rounded-md px-1 py-1 hover:bg-hover ${
            isSelected(selection, scope) ? "bg-soft" : ""
          }`}
        >
          <button
            type="button"
            onClick={() => toggle(key)}
            aria-expanded={open}
            aria-label={`${open ? "Replier" : "Déplier"} ${label}`}
            className="w-5 shrink-0 text-xs text-muted"
          >
            {open ? "▾" : "▸"}
          </button>
          <span
            className="h-2.5 w-2.5 shrink-0 rounded-full bg-field"
            style={color ? { backgroundColor: color } : undefined}
            aria-hidden
          />
          {renaming === categoryId && category ? (
            <form
              onSubmit={(e) => rename(e, category.id)}
              className="flex min-w-0 flex-1 gap-1"
            >
              <input
                aria-label="Nouveau nom de la catégorie"
                autoFocus
                value={draft}
                maxLength={60}
                onChange={(e) => setDraft(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Escape") setRenaming(null);
                }}
                className="min-w-0 flex-1 rounded border border-field bg-panel px-1 text-sm"
              />
              <button type="submit" className="text-xs text-link">
                OK
              </button>
            </form>
          ) : (
            <button
              type="button"
              onClick={() => onSelect(scope)}
              aria-current={isSelected(selection, scope) ? "true" : undefined}
              className="flex min-w-0 flex-1 items-baseline justify-between gap-2 text-left text-sm font-medium"
            >
              <span className="truncate" title={label}>
                {label}
              </span>
              <Count n={byCategory.get(categoryId) ?? 0} />
            </button>
          )}
          {category ? (
            <RowActionsButton
              id={`category-actions-${category.id}`}
              name={category.name}
              open={acting === category.id}
              onToggle={() => setActing(acting === category.id ? null : category.id)}
            />
          ) : (
            // Même retrait que les catégories : les compteurs restent alignés.
            <span className="w-6 shrink-0" aria-hidden />
          )}
        </div>
        {category && acting === category.id && (
          <div className="px-7">
            <RowActionsPanel
              id={`category-actions-${category.id}`}
              name={category.name}
              onClose={() => setActing(null)}
            >
              <button
                type="button"
                onClick={() => {
                  setActing(null);
                  setRenaming(category.id);
                  setDraft(category.name);
                }}
                aria-label={`Renommer la catégorie ${category.name}`}
                className="hover:text-fg"
              >
                Renommer
              </button>
              <button
                type="button"
                onClick={() => {
                  setActing(null);
                  setColoring(coloring === category.id ? null : category.id);
                }}
                aria-label={`Couleur de ${category.name}`}
                className="hover:text-fg"
              >
                Couleur
              </button>
              <button
                type="button"
                onClick={() => {
                  setActing(null);
                  setConfirming(category.id);
                }}
                aria-label={`Supprimer la catégorie ${category.name}`}
                className="text-danger hover:text-danger"
              >
                Supprimer
              </button>
            </RowActionsPanel>
          </div>
        )}
        {category && coloring === category.id && (
          <div
            className="flex gap-1 px-7 py-1"
            role="group"
            aria-label="Couleurs"
          >
            {CATEGORY_COLORS.map((c) => (
              <button
                key={c}
                type="button"
                aria-label={`Couleur ${c}`}
                aria-pressed={category.color === c}
                onClick={() =>
                  void run(
                    () => setCategoryColor(category.id, c),
                    () => setColoring(null),
                  )
                }
                className="h-4 w-4 rounded-full"
                style={{ backgroundColor: c }}
              />
            ))}
          </div>
        )}
        {category && confirming === category.id && (
          <div className="space-y-1 px-7 py-1 text-sm">
            <p>
              Supprimer « {category.name} » ? Ses sources passent dans « Sans
              catégorie ».
            </p>
            <div className="flex gap-2">
              <button
                type="button"
                onClick={() =>
                  void run(
                    () => deleteCategory(category.id),
                    () => setConfirming(null),
                  )
                }
                className="rounded bg-danger px-2 py-0.5 text-xs text-page"
              >
                Supprimer la catégorie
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
        )}
        {open && (
          <div className="pl-3">
            <SourceList
              sources={members}
              onChanged={onChanged}
              selectedId={selection?.kind === "source" ? selection.id : null}
              onSelect={(id) => onSelect({ kind: "source", id })}
              unread={unread}
              categories={categories}
              emptyText="Aucune source : glissez-en une ici."
            />
          </div>
        )}
      </section>
    );
  }

  const allScope: Scope = { kind: "all" };
  const keptScope: Scope = { kind: "kept" };

  return (
    <div className="space-y-1 p-2">
      <button
        type="button"
        onClick={() => onSelect(allScope)}
        aria-current={isSelected(selection, allScope) ? "true" : undefined}
        className={`flex w-full items-baseline justify-between rounded-md px-2 py-1.5 text-left text-sm hover:bg-hover ${
          isSelected(selection, allScope) ? "bg-soft" : ""
        }`}
      >
        <span>Tous</span>
        <Count n={total} />
      </button>
      <button
        type="button"
        onClick={() => onSelect(keptScope)}
        aria-current={isSelected(selection, keptScope) ? "true" : undefined}
        className={`flex w-full items-baseline justify-between rounded-md px-2 py-1.5 text-left text-sm hover:bg-hover ${
          isSelected(selection, keptScope) ? "bg-soft" : ""
        }`}
      >
        <span>★ À lire plus tard</span>
        {kept > 0 && (
          <span
            className="shrink-0 text-xs text-warn"
            aria-label={`${kept} gardés`}
          >
            {kept}
          </span>
        )}
      </button>
      {PAGES.map(([id, label]) => (
        <button
          key={id}
          type="button"
          onClick={() => onOpenPage(id)}
          aria-current={page === id ? "true" : undefined}
          className={`flex w-full items-baseline justify-between rounded-md px-2 py-1.5 text-left text-sm hover:bg-hover ${
            page === id ? "bg-soft" : ""
          }`}
        >
          <span>{label}</span>
          {id === "health" && troubled > 0 && (
            <span className="shrink-0 text-xs text-warn" aria-label={`${troubled} à corriger`}>
              {troubled}
            </span>
          )}
        </button>
      ))}

      {error && (
        <p role="alert" className="px-2 text-sm text-danger">
          {error}
        </p>
      )}

      {categories.length === 0 ? (
        <SourceList
          sources={sources}
          onChanged={onChanged}
          selectedId={selection?.kind === "source" ? selection.id : null}
          onSelect={(id) => onSelect({ kind: "source", id })}
          unread={unread}
        />
      ) : (
        <>
          {categories.map((c) =>
            group(
              `c${c.id}`,
              c.id,
              c.name,
              sources.filter((s) => s.categoryId === c.id),
              c,
            ),
          )}
          {group("none", null, "Sans catégorie", uncategorized)}
        </>
      )}

      {creating ? (
        <form onSubmit={create} className="flex gap-1 px-2">
          <input
            aria-label="Nom de la catégorie"
            autoFocus
            value={draft}
            maxLength={60}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") setCreating(false);
            }}
            placeholder="IA, sécurité, anime…"
            className="min-w-0 flex-1 rounded border border-field bg-panel px-2 py-0.5 text-sm"
          />
          <button type="submit" className="text-xs text-link">
            Créer
          </button>
        </form>
      ) : (
        <button
          type="button"
          onClick={() => {
            setCreating(true);
            setRenaming(null);
            setDraft("");
          }}
          className="px-2 text-xs text-muted hover:text-fg"
        >
          + Nouvelle catégorie
        </button>
      )}
    </div>
  );
}
