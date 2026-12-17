/// <reference types="node" />
import { readdirSync, readFileSync } from "node:fs";
import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import {
  findPalette,
  PALETTES,
  preview,
  resolve,
  STORAGE_KEY,
  useAppearance,
  type Appearance,
} from "./appearance";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);
const root = document.documentElement;

/** Mode du système, et de quoi le changer. */
function system(dark: boolean) {
  let follow = () => {};
  const query = {
    matches: dark,
    addEventListener: (_: string, f: () => void) => (follow = f),
    removeEventListener: vi.fn(),
  };
  vi.stubGlobal("matchMedia", () => query);
  return (next: boolean) => {
    query.matches = next;
    act(() => follow());
  };
}

describe("resolve", () => {
  it("suit le réglage, le système, puis les modes du thème", () => {
    const of = (palette: string, mode: Appearance["mode"], dark: boolean) =>
      resolve({ palette, mode, compact: false, imageStrength: 100 }, dark);
    expect(of("ocean", "system", true)).toEqual({ palette: "ocean", theme: "dark" });
    expect(of("ocean", "system", false).theme).toBe("light");
    expect(of("ocean", "light", true).theme).toBe("light");
    expect(of("neon", "light", false).theme).toBe("dark");
    expect(of("papier", "dark", true).theme).toBe("light");
    expect(of("inconnu", "dark", true)).toEqual({ palette: "base", theme: "dark" });
  });
});

describe("useAppearance", () => {
  let saved: Appearance;
  let image: string | null;
  let mica: boolean;
  beforeEach(() => {
    localStorage.clear();
    image = null;
    mica = false;
    saved = { palette: "sakura", mode: "system", compact: true, imageStrength: 100 };
    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === "set_appearance") saved = args as unknown as Appearance;
      if (cmd === "get_background") return image;
      if (cmd === "set_glass") return mica && (args as { shown: boolean }).shown;
      return cmd.endsWith("_appearance") ? saved : undefined;
    });
  });
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
    vi.unstubAllGlobals();
  });
  const titleBars = () =>
    invokeMock.mock.calls.filter(([c]) => c === "set_title_bar").map(([, a]) => a);

  it("applique le réglage, suit le système et garde le thème pour le lancement suivant", async () => {
    const change = system(true);
    const { result } = renderHook(() => useAppearance());
    await waitFor(() => expect(root.dataset.palette).toBe("sakura"));
    expect(root.dataset.theme).toBe("dark");
    expect(result.current.appearance.compact).toBe(true);
    change(false);
    expect(root.dataset.theme).toBe("light");
    expect(JSON.parse(localStorage.getItem(STORAGE_KEY)!).shown).toEqual({
      palette: "sakura",
      theme: "light",
    });
    // La barre de titre suit déjà le système : rien ne lui est imposé.
    expect(titleBars()).toEqual([{ theme: null }]);

    await act(() => result.current.change({ palette: "neon", mode: "system", compact: false, imageStrength: 100 }));
    expect(root.dataset).toMatchObject({ palette: "neon", theme: "dark" });
    expect(titleBars().slice(-1)[0]).toEqual({ theme: "dark" });

    saved = { palette: "manga", mode: "light", compact: false, imageStrength: 100 };
    act(() => result.current.reload());
    await waitFor(() => expect(root.dataset.palette).toBe("manga"));
  });

  it("part du dernier thème affiché, même si Rust ne répond pas", async () => {
    system(true);
    localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({ palette: "foret", mode: "light", compact: true, imageStrength: 100 }),
    );
    invokeMock.mockRejectedValue("base occupée");
    const { result } = renderHook(() => useAppearance());
    await act(async () => {});
    expect(root.dataset).toMatchObject({ palette: "foret", theme: "light" });
    expect(result.current.appearance.compact).toBe(true);
  });

  it("garde le thème choisi quand l'enregistrement échoue", async () => {
    system(true);
    const { result } = renderHook(() => useAppearance());
    await waitFor(() => expect(root.dataset.palette).toBe("sakura"));
    invokeMock.mockRejectedValue("disque plein");
    await expect(
      act(() => result.current.change({ ...saved, palette: "ocean" })),
    ).rejects.toBe("disque plein");
    expect(root.dataset.palette).toBe("sakura");
    preview({ palette: "ocean", theme: "light" });
    expect(root.dataset.palette).toBe("ocean");
    preview(null);
    expect(root.dataset).toMatchObject({ palette: "sakura", theme: "dark" });
  });

  it("affiche l'image de fond gardée, l'enlève, et annonce son intensité", async () => {
    system(true);
    image = "data:image/jpeg;base64,/9j/4AA=";
    saved = { ...saved, imageStrength: 40 };
    const { result } = renderHook(() => useAppearance());
    await waitFor(() => expect(result.current.background).toBe(image));
    expect(root.dataset.image).toBe("");
    expect(root.style.getPropertyValue("--image-strength")).toBe("0.4");
    await act(() => result.current.removeBackground());
    expect(invokeMock).toHaveBeenCalledWith("set_background", { image: null });
    expect(root.dataset.image).toBeUndefined();
  });

  it("« Verre » laisse voir le bureau quand le système sait le faire, et sans image", async () => {
    system(true);
    mica = true;
    saved = { ...saved, palette: "verre" };
    const glass = () =>
      invokeMock.mock.calls.filter(([c]) => c === "set_glass").map(([, a]) => a);
    const { result } = renderHook(() => useAppearance());
    await waitFor(() => expect(root.dataset.glass).toBe(""));
    await act(() => result.current.change({ ...saved, palette: "ocean" }));
    expect(root.dataset.glass).toBeUndefined();
    expect(glass()).toEqual([{ shown: true }, { shown: false }]);
    cleanup();

    mica = false;
    saved = { ...saved, palette: "verre" };
    renderHook(() => useAppearance());
    await act(async () => {});
    expect(root.dataset.glass).toBeUndefined();

    cleanup();
    invokeMock.mockClear();
    localStorage.clear();
    image = "data:image/jpeg;base64,/9j/4AA=";
    renderHook(() => useAppearance());
    await waitFor(() => expect(root.dataset.image).toBe(""));
    expect(glass()).toEqual([]);
  });
});

describe("theme.js", () => {
  const run = () => new Function(readFileSync("public/theme.js", "utf8"))();
  afterEach(() => vi.unstubAllGlobals());

  it("remet le dernier thème affiché, ou celui de base si rien n'est lisible", () => {
    system(false);
    localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({ shown: { palette: "verre", theme: "dark" } }),
    );
    run();
    expect(root.dataset).toMatchObject({ palette: "verre", theme: "dark" });
    for (const bad of ["", "{", "null", "{}", '{"shown":{"palette":"<b>","theme":"rose"}}']) {
      localStorage.setItem(STORAGE_KEY, bad);
      run();
      expect(root.dataset, bad).toMatchObject({ palette: "base", theme: "light" });
    }
  });
});

// --- Feuille de style ---------------------------------------------------------

type Rgba = [number, number, number, number];
const css = readFileSync("src/themes.css", "utf8").replace(/\/\*[\s\S]*?\*\//g, "");

/** Variables d'un thème dans un mode, dans l'ordre où le navigateur les applique. */
function variables(id: string, theme: string): Map<string, string> {
  const vars = new Map<string, string>();
  const selectors = ["[data-palette]", `[data-palette="${id}"]`].flatMap((s) =>
    theme === "light" ? [s, `${s}[data-theme="light"]`] : [s],
  );
  // Même poids que dans le navigateur : le bloc clair de base passe avant ceux du thème.
  for (const wanted of selectors) {
    for (const [, list, body] of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      if (!list.split(",").some((s) => s.trim() === wanted)) continue;
      for (const [, k, v] of body.matchAll(/--([a-z-]+):\s*((?:"[^"]*"|[^;"])+);/g)) vars.set(k, v);
    }
  }
  return vars;
}

function color(value: string): Rgba {
  const mix = /^color-mix\(in srgb, (#\w+) (\d+)%, transparent\)$/.exec(value);
  if (mix) return [...color(mix[1]).slice(0, 3), Number(mix[2]) / 100] as Rgba;
  const rgba = /^rgba\((\d+), (\d+), (\d+), ([\d.]+)\)$/.exec(value);
  if (rgba) return rgba.slice(1).map(Number) as Rgba;
  const hex = /^#([0-9a-f]{6})$/i.exec(value);
  if (!hex) throw new Error(`couleur illisible : ${value}`);
  const n = parseInt(hex[1], 16);
  return [n >> 16, (n >> 8) & 255, n & 255, 1];
}

const over = (top: Rgba, under: Rgba): Rgba =>
  [0, 1, 2].map((i) => top[i] * top[3] + under[i] * (1 - top[3])).concat(1) as Rgba;

function luminance(c: Rgba): number {
  const [r, g, b] = c.slice(0, 3).map((v) => {
    const x = v / 255;
    return x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: Rgba, b: Rgba): number {
  const [x, y] = [luminance(a), luminance(b)].sort((m, n) => n - m);
  return (x + 0.05) / (y + 0.05);
}

describe("thèmes", () => {
  const looks = PALETTES.flatMap((p) => p.themes.map((t) => [p.id, t] as const));

  it.each(looks)("%s en %s : les textes sont lisibles partout", (id, theme) => {
    const vars = variables(id, theme);
    const get = (name: string) => color(vars.get(name)!);
    const page = get("bg");
    const under = ["bg", "sidebar", "panel", "card-hover", "accent-soft"].map(
      (name) => [name, over(get(name), page)] as const,
    );
    const weak: string[] = [];
    const check = (text: string, name: string, back: Rgba) => {
      const ratio = contrast(get(text), back);
      if (ratio < 4.5) weak.push(`${text} sur ${name} : ${ratio.toFixed(2)}`);
    };
    for (const [name, back] of under)
      for (const text of ["text", "muted", "accent-text", "danger-text", "warn-text", "ok-text"])
        check(text, name, back);
    check("on-accent", "accent", get("accent"));
    check("bg", "danger-text", get("danger-text"));
    expect(weak).toEqual([]);
  });

  // L'image peut être blanche ou noire à n'importe quel endroit.
  it.each(looks.filter(([id]) => findPalette(id).image !== false))(
    "%s en %s : les textes sont lisibles sur n'importe quelle image de fond",
    (id, theme) => {
      const vars = variables(id, theme);
      const get = (name: string) => color(vars.get(name)!);
      // Mêmes pourcentages que dans `index.css`.
      const rules = readFileSync("src/index.css", "utf8");
      const percent = (ink: string) =>
        Number(new RegExp(`--ink-${ink}: color-mix\\(in srgb, var\\(--[a-z-]+\\) (\\d+)%`).exec(rules)![1]) / 100;
      const faded = (c: Rgba, by: number): Rgba => [c[0], c[1], c[2], c[3] * by];
      const inks = {
        muted: "muted",
        link: "accent-text",
        danger: "danger-text",
        warn: "warn-text",
        ok: "ok-text",
      };
      const max = Number(vars.get("image-max"));
      expect(max).toBeGreaterThan(0.1);
      const weak: string[] = [];
      for (const pixel of [0, 255]) {
        const page = over([pixel, pixel, pixel, max], get("bg"));
        for (const under of [page, over(faded(get("sidebar"), percent("side")), page)]) {
          for (const back of [
            under,
            over(get("accent-soft"), under),
            over(faded(get("text"), percent("hover")), under),
            over(get("panel"), under),
          ]) {
            if (contrast(get("text"), back) < 4.5) weak.push("text");
            for (const [ink, name] of Object.entries(inks)) {
              const strong = over(faded(get("text"), percent(ink)), get(name));
              if (contrast(strong, back) < 4.5) weak.push(`${ink} sur ${pixel}`);
            }
          }
        }
      }
      expect(weak).toEqual([]);
    },
  );

  it("chaque thème de la feuille de style est proposé, et inversement", () => {
    const styled = new Set([...css.matchAll(/data-palette="([a-z]+)"/g)].map((m) => m[1]));
    expect([...styled, "base"].sort()).toEqual(PALETTES.map((p) => p.id).sort());
    expect(findPalette("rien").id).toBe("base");
  });

  it("rien n'est téléchargé", () => {
    for (const [, url] of css.matchAll(/url\("([^"]*)/g)) expect(url).toMatch(/^data:image\/svg/);
    expect(css).not.toContain("@import");
  });

  it("les composants n'ont aucune teinte en dur", () => {
    const hard =
      /\b(bg|text|border|ring|divide|accent|decoration)(-[lrtb])?-(white|black|(slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)-\d+)|\bdark:/;
    const files = readdirSync("src", { recursive: true, encoding: "utf8" });
    const found = files
      .filter((f) => f.endsWith(".tsx") && !f.includes(".test."))
      .filter((f) => hard.test(readFileSync(`src/${f}`, "utf8")));
    expect(found).toEqual([]);
  });
});
