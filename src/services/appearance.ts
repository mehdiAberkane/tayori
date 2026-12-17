import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getBackground, pickBackground, setBackground } from "./background";

export type Theme = "dark" | "light";
export type Mode = "system" | Theme;

/** Réglage de l'apparence, gardé dans la base. */
export interface Appearance {
  palette: string;
  /** Clair, sombre, ou celui du système. */
  mode: Mode;
  /** Liste d'articles compacte : plus de lignes, sans résumé. */
  compact: boolean;
  /** Intensité de l'image de fond, en % de ce que le thème permet (10 à 100). */
  imageStrength: number;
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
  /** Faux : rien ne passe derrière les textes, même pas une image de fond. */
  image?: false;
}

const BOTH = ["dark", "light"] as const;

/** Les thèmes, dans l'ordre des réglages. Leurs couleurs sont dans `themes.css`. */
export const PALETTES: readonly Palette[] = [
  { id: "base", label: "Thème de base", themes: BOTH },
  { id: "foret", label: "Forêt", themes: BOTH },
  { id: "verre", label: "Verre", themes: BOTH },
  { id: "contraste", label: "Contraste élevé", themes: BOTH, image: false },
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

export const DEFAULT_APPEARANCE: Appearance = {
  palette: "base",
  mode: "system",
  compact: false,
  imageStrength: 100,
};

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

/** Laisse voir le bureau derrière la fenêtre ; rend faux si le système ne sait pas faire. */
function setGlass(shown: boolean): Promise<boolean> {
  return invoke<boolean>("set_glass", { shown });
}

const darkQuery = () => window.matchMedia?.("(prefers-color-scheme: dark)");

function stored(): Appearance | null {
  try {
    const { palette, mode, compact, imageStrength } = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "");
    return typeof palette === "string" && MODES.some((m) => m.id === mode)
      ? {
          palette,
          mode,
          compact: compact === true,
          imageStrength: typeof imageStrength === "number" ? imageStrength : 100,
        }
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
  /** Image de fond, en adresse `data:`. */
  background: string | null;
  chooseBackground: () => Promise<void>;
  removeBackground: () => Promise<void>;
}

/** Applique l'apparence choisie à la fenêtre. À n'employer qu'une fois, dans `App`. */
export function useAppearance(): AppearanceControl {
  const [appearance, setAppearance] = useState(() => stored() ?? DEFAULT_APPEARANCE);
  const [systemDark, setSystemDark] = useState(() => darkQuery()?.matches ?? true);
  const [background, setImage] = useState<string | null>();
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

  useEffect(() => {
    let left = false;
    getBackground()
      .then((image) => {
        if (!left) setImage((since) => (since === undefined ? image : since));
      })
      .catch(() => {
        // Image illisible : le décor du thème reste.
        if (!left) setImage((since) => since ?? null);
      });
    return () => {
      left = true;
    };
  }, []);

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

  useEffect(() => {
    const { dataset, style } = document.documentElement;
    if (background) dataset.image = "";
    else delete dataset.image;
    style.setProperty("--image-strength", String(appearance.imageStrength / 100));
  }, [background, appearance.imageStrength]);

  // « Verre » laisse voir le bureau, là où le système le permet et sans image.
  const glass = palette === "verre" && background === null;
  const glassShown = useRef(false);
  useEffect(() => {
    const { dataset } = document.documentElement;
    delete dataset.glass;
    if (!glass && !glassShown.current) return;
    let left = false;
    glassShown.current = glass;
    setGlass(glass)
      .then((shown) => {
        if (shown && !left) dataset.glass = "";
      })
      .catch(() => {
        // Refusé : le thème garde son propre décor.
      });
    return () => {
      left = true;
    };
  }, [glass]);

  const chooseBackground = useCallback(async () => {
    const image = await pickBackground();
    if (image === null) return;
    await setBackground(image);
    setImage(image);
  }, []);
  const removeBackground = useCallback(async () => {
    await setBackground(null);
    setImage(null);
  }, []);

  const change = useCallback(async (next: Appearance) => {
    const id = ++asked.current;
    const saved = await saveAppearance(next);
    if (id === asked.current) setAppearance(saved);
  }, []);

  return {
    appearance,
    change,
    reload,
    background: background ?? null,
    chooseBackground,
    removeBackground,
  };
}
