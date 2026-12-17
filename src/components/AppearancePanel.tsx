import { useEffect, useState } from "react";
import {
  findPalette,
  MODES,
  PALETTES,
  preview,
  themeOf,
  type Appearance,
  type Mode,
  type Theme,
} from "../services/appearance";
import { errorMessage } from "../services/sources";

interface Props {
  appearance: Appearance;
  onChange: (next: Appearance) => Promise<void>;
}

/** Réglages de l'apparence : thème, clair ou sombre, liste compacte. */
export function AppearancePanel({ appearance, onChange }: Props) {
  const [error, setError] = useState<string | null>(null);
  const current = findPalette(appearance.palette);
  const oneTheme = current.themes.length === 1;
  // Les vignettes sont dans le mode affiché, quand le thème l'a.
  const shown: Theme = document.documentElement.dataset.theme === "light" ? "light" : "dark";
  const wanted: Theme = appearance.mode === "system" || oneTheme ? shown : appearance.mode;

  // Quitter les réglages pendant un aperçu remet le thème choisi.
  useEffect(() => () => preview(null), []);

  function save(next: Appearance) {
    setError(null);
    onChange(next).catch((err) => setError(errorMessage(err)));
  }

  return (
    <section aria-label="Apparence" className="space-y-3">
      <h3 className="text-sm font-semibold">Apparence</h3>
      {error && (
        <p role="alert" className="text-sm text-danger">
          {error}
        </p>
      )}
      <div
        role="group"
        aria-label="Thème"
        onMouseLeave={() => preview(null)}
        className="grid grid-cols-[repeat(auto-fill,minmax(7.5rem,1fr))] gap-2"
      >
        {PALETTES.map((p) => {
          const on = p.id === current.id;
          const look = { palette: p.id, theme: themeOf(p, wanted) };
          return (
            <button
              key={p.id}
              type="button"
              aria-pressed={on}
              onMouseEnter={() => preview(look)}
              onFocus={() => preview(look)}
              onBlur={() => preview(null)}
              onClick={() => save({ ...appearance, palette: p.id })}
              className={`rounded-md border-2 p-1 text-left text-xs ${
                on ? "border-accent font-semibold" : "border-line hover:border-field"
              }`}
            >
              <span
                data-palette={look.palette}
                data-theme={look.theme}
                className="theme-sample"
                aria-hidden
              >
                <span className="theme-sample-side" />
                <span className="theme-sample-list">
                  <span />
                  <span />
                  <span />
                </span>
              </span>
              <span className="block px-1 pt-1">{p.label}</span>
            </button>
          );
        })}
      </div>
      <label className="flex items-center justify-between gap-4 text-sm">
        Clair ou sombre
        <select
          value={appearance.mode}
          disabled={oneTheme}
          onChange={(e) => save({ ...appearance, mode: e.target.value as Mode })}
          className="rounded border border-field bg-panel px-2 py-1 disabled:opacity-60"
        >
          {MODES.map((m) => (
            <option key={m.id} value={m.id}>
              {m.label}
            </option>
          ))}
        </select>
      </label>
      {oneTheme && (
        <p className="text-xs text-muted">
          « {current.label} » n'existe qu'en {current.themes[0] === "dark" ? "sombre" : "clair"}.
        </p>
      )}
      <label className="flex items-center justify-between gap-4 text-sm">
        Liste d'articles compacte, sans les résumés
        <input
          type="checkbox"
          checked={appearance.compact}
          onChange={(e) => save({ ...appearance, compact: e.target.checked })}
        />
      </label>
    </section>
  );
}
