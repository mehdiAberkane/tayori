import { useEffect, useState } from "react";
import {
  findPalette,
  MODES,
  PALETTES,
  preview,
  themeOf,
  type Appearance,
  type AppearanceControl,
  type Mode,
  type Theme,
} from "../services/appearance";
import { errorMessage } from "../services/sources";

interface Props {
  control: Omit<AppearanceControl, "reload">;
}

/** Réglages de l'apparence : thème, clair ou sombre, image de fond, liste compacte. */
export function AppearancePanel({ control }: Props) {
  const { appearance, background } = control;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const current = findPalette(appearance.palette);
  const oneTheme = current.themes.length === 1;
  // Les vignettes sont dans le mode affiché, quand le thème l'a.
  const shown: Theme = document.documentElement.dataset.theme === "light" ? "light" : "dark";
  const wanted: Theme = appearance.mode === "system" || oneTheme ? shown : appearance.mode;

  // Quitter les réglages pendant un aperçu remet le thème choisi.
  useEffect(() => () => preview(null), []);

  function run(action: Promise<void>) {
    setError(null);
    return action.catch((err) => setError(errorMessage(err)));
  }
  const save = (next: Appearance) => void run(control.change(next));

  function changeImage(action: () => Promise<void>) {
    setBusy(true);
    void run(action()).finally(() => setBusy(false));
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
      <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
        Image de fond
        <span className="flex gap-2">
          {background && (
            <button
              type="button"
              disabled={busy}
              onClick={() => changeImage(control.removeBackground)}
              className="rounded border border-field bg-panel px-3 py-1 disabled:opacity-60"
            >
              Enlever l'image
            </button>
          )}
          <button
            type="button"
            disabled={busy}
            onClick={() => changeImage(control.chooseBackground)}
            className="rounded border border-field bg-panel px-3 py-1 disabled:opacity-60"
          >
            {background ? "Changer l'image…" : "Choisir une image…"}
          </button>
        </span>
      </div>
      {background && current.image !== false && (
        <label className="flex items-center justify-between gap-4 text-sm">
          Intensité de l'image
          <input
            type="range"
            min={10}
            max={100}
            step={10}
            value={appearance.imageStrength}
            onChange={(e) => save({ ...appearance, imageStrength: Number(e.target.value) })}
            className="w-40 accent-accent"
          />
        </label>
      )}
      <p className="text-xs text-muted">
        {current.image === false
          ? `« ${current.label} » n'affiche pas d'image, pour que les textes ressortent.`
          : "L'image reste sur ce PC, réduite, et n'est pas dans la sauvegarde. Elle est toujours pâlie ou assombrie pour que les textes restent lisibles."}
      </p>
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
