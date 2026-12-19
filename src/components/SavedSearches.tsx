import type { SavedSearch } from "../services/searches";

interface Props {
  searches: SavedSearch[];
  onOpen: (search: SavedSearch) => void;
  onDelete: (search: SavedSearch) => void;
}

/** Recherches enregistrées, sous les sources, avec leurs non-lus (TAY-66). */
export function SavedSearches({ searches, onOpen, onDelete }: Props) {
  if (searches.length === 0) return null;
  return (
    <section
      aria-label="Recherches enregistrées"
      className="space-y-1 px-2 pb-2"
    >
      <h3 className="px-2 pt-2 text-xs font-semibold text-muted">Recherches</h3>
      <ul>
        {searches.map((s) => (
          <li
            key={s.id}
            className="group flex items-center rounded-md hover:bg-hover"
          >
            <button
              type="button"
              onClick={() => onOpen(s)}
              title={s.search || undefined}
              className="flex min-w-0 flex-1 items-baseline justify-between gap-2 px-2 py-1.5 text-left text-sm"
            >
              <span className="truncate">⌕ {s.name}</span>
              {s.unread > 0 && (
                <span
                  className="shrink-0 text-xs tabular-nums text-link"
                  aria-label={`${s.unread} non lus`}
                >
                  {s.unread}
                </span>
              )}
            </button>
            <button
              type="button"
              onClick={() => onDelete(s)}
              aria-label={`Oublier la recherche ${s.name}`}
              className="invisible shrink-0 px-1.5 text-xs text-muted group-hover:visible focus:visible"
            >
              ×
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}
