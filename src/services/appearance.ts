import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

export type Theme = "dark" | "light";
export type Mode = "system" | Theme;

/** Réglage de l'apparence, gardé dans la base. */
export interface Appearance {
  palette: string;
  /** Clair, sombre, ou celui du système. */
  mode: Mode;
  /** Liste d'articles compacte : plus de lignes, sans résumé. */
  compact: boolean;
}

/** Ce qui est affiché : un thème, dans un de ses modes. */
export interface Shown {
  palette: string;
  theme: Theme;
}

export interface Palette {
  id: string;
  label: string;
  /** Un thème à un seul mode l'affiche toujours, quel que soit le réglage. */
  themes: readonly Theme[];
}

const BOTH = ["dark", "light"] as const;

/** Les thèmes, dans l'ordre des réglages. Leurs couleurs sont dans `themes.css`. */
export const PALETTES: readonly Palette[] = [
  { id: "base", label: "Thème de base", themes: BOTH },
  { id: "foret", label: "Forêt", themes: BOTH },
  { id: "verre", label: "Verre", themes: BOTH },
  { id: "contraste", label: "Contraste élevé", themes: BOTH },
  { id: "neon", label: "Néon", themes: ["dark"] },
  { id: "manga", label: "Manga", themes: BOTH },
  { id: "papier", label: "Papier", themes: ["light"] },
  { id: "terminal", label: "Terminal", themes: ["dark"] },
  { id: "sakura", label: "Sakura", themes: BOTH },
  { id: "ocean", label: "Océan", themes: BOTH },
];

export const MODES: readonly { id: Mode; label: string }[] = [
  { id: "system", label: "Celui du système" },
  { id: "dark", label: "Sombre" },
  { id: "light", label: "Clair" },
];

export const DEFAULT_APPEARANCE: Appearance = { palette: "base", mode: "system", compact: false };

/** Dernier thème affiché, relu par `public/theme.js` au lancement suivant. */
export const STORAGE_KEY = "tayori.appearance";

/** Un thème inconnu (base d'une version plus récente) redevient celui de base. */
export function findPalette(id: string): Palette {
  return PALETTES.find((p) => p.id === id) ?? PALETTES[0];
}

export function themeOf(palette: Palette, wanted: Theme): Theme {
  return palette.themes.includes(wanted) ? wanted : palette.themes[0];
}

export function resolve({ palette, mode }: Appearance, systemDark: boolean): Shown {
  const found = findPalette(palette);
  const wanted = mode === "system" ? (systemDark ? "dark" : "light") : mode;
  return { palette: found.id, theme: themeOf(found, wanted) };
}

function apply({ palette, theme }: Shown) {
  document.documentElement.dataset.palette = palette;
  document.documentElement.dataset.theme = theme;
}

/** Thème choisi, remis en place à la fin d'un aperçu. */
let chosen: Shown | null = null;

/** Montre un thème sur toute la fenêtre ; `null` remet celui qui est choisi. */
export function preview(shown: Shown | null) {
  const next = shown ?? chosen;
  if (next) apply(next);
}

export function getAppearance(): Promise<Appearance> {
  return invoke<Appearance>("get_appearance");
}

export function saveAppearance(appearance: Appearance): Promise<Appearance> {
  return invoke<Appearance>("set_appearance", { ...appearance });
}

/** Accorde la barre de titre ; `null` la laisse suivre le système. */
function setTitleBar(theme: Theme | null): Promise<void> {
  return invoke<void>("set_title_bar", { theme });
}

const darkQuery = () => window.matchMedia?.("(prefers-color-scheme: dark)");

function stored(): Appearance | null {
  try {
    const { palette, mode, compact } = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "");
    return typeof palette === "string" && MODES.some((m) => m.id === mode)
      ? { palette, mode, compact: compact === true }
      : null;
  } catch {
    return null;
  }
}

export interface AppearanceControl {
  appearance: Appearance;
  change: (next: Appearance) => Promise<void>;
  /** Relit le réglage (après une restauration). */
  reload: () => void;
}

/** Applique l'apparence choisie à la fenêtre. À n'employer qu'une fois, dans `App`. */
export function useAppearance(): AppearanceControl {
  const [appearance, setAppearance] = useState(() => stored() ?? DEFAULT_APPEARANCE);
  const [systemDark, setSystemDark] = useState(() => darkQuery()?.matches ?? true);
  const asked = useRef(0);

  useEffect(() => {
    const query = darkQuery();
    if (!query) return;
    const follow = () => setSystemDark(query.matches);
    query.addEventListener("change", follow);
    return () => query.removeEventListener("change", follow);
  }, []);

  const reload = useCallback(() => {
    const id = ++asked.current;
    getAppearance()
      .then((saved) => {
        if (id === asked.current) setAppearance(saved);
      })
      .catch(() => {
        // Réglage illisible : la fenêtre garde le dernier thème affiché.
      });
  }, []);
  useEffect(reload, [reload]);

  const { palette, theme } = resolve(appearance, systemDark);
  useEffect(() => {
    chosen = { palette, theme };
    apply(chosen);
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify({ ...appearance, shown: chosen }));
    } catch {
      // Sans stockage local, le thème n'apparaît qu'une fois l'application prête.
    }
  }, [appearance, palette, theme]);

  // Un mode imposé (choisi, ou le seul du thème) vaut aussi pour la barre de titre.
  const follows = appearance.mode === "system" && findPalette(palette).themes.length > 1;
  const titleBar = follows ? null : theme;
  useEffect(() => {
    setTitleBar(titleBar).catch(() => {
      // Refusé ou absent sur ce système : la barre garde son aspect.
    });
  }, [titleBar]);

  const change = useCallback(async (next: Appearance) => {
    const id = ++asked.current;
    const saved = await saveAppearance(next);
    if (id === asked.current) setAppearance(saved);
  }, []);

  return { appearance, change, reload };
}
