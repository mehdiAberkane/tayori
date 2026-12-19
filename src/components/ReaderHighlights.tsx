import { useState } from "react";
import {
  addHighlight,
  deleteHighlight,
  MAX_HIGHLIGHT_CHARS,
  setHighlightNote,
  type Highlight,
} from "../services/highlights";
import { errorMessage } from "../services/sources";

interface Props {
  articleId: number;
  highlights: Highlight[];
  /** Passage sélectionné qu'on s'apprête à surligner ; `null` : rien en cours. */
  draft: string | null;
  onDraftClose: () => void;
  onChange: (highlights: Highlight[]) => void;
}

/** Surlignages d'un article : ajout avec une note, liste, note modifiable (TAY-69). */
export function ReaderHighlights({
  articleId,
  highlights,
  draft,
  onDraftClose,
  onChange,
}: Props) {
  const [note, setNote] = useState("");
  const [editing, setEditing] = useState<{ id: number; note: string } | null>(
    null,
  );
  const [error, setError] = useState<string | null>(null);

  async function save(event: React.FormEvent) {
    event.preventDefault();
    if (draft === null) return;
    setError(null);
    try {
      const added = await addHighlight(articleId, draft, note);
      onChange([...highlights, added]);
      setNote("");
      onDraftClose();
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  async function saveNote(event: React.FormEvent) {
    event.preventDefault();
    if (!editing) return;
    setError(null);
    try {
      await setHighlightNote(editing.id, editing.note);
      const note = editing.note.trim();
      onChange(
        highlights.map((h) => (h.id === editing.id ? { ...h, note } : h)),
      );
      setEditing(null);
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  async function remove(id: number) {
    setError(null);
    try {
      await deleteHighlight(id);
      onChange(highlights.filter((h) => h.id !== id));
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  if (draft === null && highlights.length === 0 && !error) return null;
  return (
    <section
      aria-label="Mes surlignages"
      className="mt-6 space-y-2 border-t border-line pt-4 text-sm"
    >
      {draft !== null && (
        <form
          onSubmit={save}
          className="space-y-1"
          aria-label="Nouveau surlignage"
        >
          <blockquote className="border-l-4 border-warn pl-2 italic">
            {draft}
          </blockquote>
          <input
            value={note}
            onChange={(e) => setNote(e.target.value)}
            maxLength={MAX_HIGHLIGHT_CHARS}
            placeholder="Note (facultative)"
            aria-label="Note"
            className="w-full rounded border border-field bg-page px-2 py-1 text-sm"
            autoFocus
          />
          <div className="flex gap-2 text-xs">
            <button
              type="submit"
              className="rounded bg-accent px-2 py-0.5 text-on-accent"
            >
              Surligner
            </button>
            <button
              type="button"
              onClick={() => {
                setNote("");
                onDraftClose();
              }}
              className="text-link hover:underline"
            >
              Annuler
            </button>
          </div>
        </form>
      )}
      {highlights.length > 0 && (
        <>
          <h3 className="font-semibold">Mes surlignages</h3>
          <ul className="space-y-2">
            {highlights.map((h) => (
              <li key={h.id} className="space-y-1">
                <blockquote className="border-l-4 border-warn pl-2">
                  {h.quote}
                </blockquote>
                {editing?.id === h.id ? (
                  <form onSubmit={saveNote} className="flex gap-2 text-xs">
                    <input
                      value={editing.note}
                      onChange={(e) =>
                        setEditing({ id: h.id, note: e.target.value })
                      }
                      maxLength={MAX_HIGHLIGHT_CHARS}
                      aria-label="Note"
                      className="flex-1 rounded border border-field bg-page px-2 py-0.5"
                      autoFocus
                    />
                    <button type="submit" className="text-link hover:underline">
                      Enregistrer
                    </button>
                  </form>
                ) : (
                  <p className="flex flex-wrap gap-3 text-xs">
                    {h.note && <span className="text-fg">{h.note}</span>}
                    <button
                      type="button"
                      onClick={() => setEditing({ id: h.id, note: h.note })}
                      className="text-link hover:underline"
                    >
                      {h.note ? "Modifier la note" : "Ajouter une note"}
                    </button>
                    <button
                      type="button"
                      onClick={() => void remove(h.id)}
                      className="text-danger hover:underline"
                    >
                      Effacer
                    </button>
                  </p>
                )}
              </li>
            ))}
          </ul>
        </>
      )}
      {error && (
        <p role="alert" className="text-xs text-danger">
          {error}
        </p>
      )}
    </section>
  );
}
