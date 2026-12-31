import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { SettingsPanel } from "./SettingsPanel";
import type { Source } from "../services/sources";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

const source: Source = {
  id: 5,
  feedUrl: "https://exemple.fr/feed",
  siteUrl: null,
  title: "Exemple",
  categoryId: null,
  lastFetchedAt: null,
  lastError: null,
  createdAt: 0,
  refreshIntervalMinutes: null,
  consecutiveFailures: 0,
  kind: "feed",
  linkSelector: null,
};

function routes() {
  invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
    if (cmd === "get_settings") return { refreshIntervalMinutes: 30, keepReadDays: 30, loadImages: true, genericUserAgent: false };
    if (cmd === "get_watchlist") return { products: [], projects: [], notify: true, missingEcosystems: [] };
    if (cmd === "get_ai_settings") return { provider: "off", ollamaModel: "", hasClaudeKey: false };
    if (cmd === "get_database_size") return 12_582_912;
    if (cmd === "sync_status")
      return { folder: null, computer: "Mac", lastAt: null, lastError: null, computers: [] };
    if (cmd === "update_settings") return args;
    if (cmd === "set_source_interval") return true;
    throw new Error(cmd);
  });
}

const appearance = {
  appearance: { palette: "base", mode: "system" as const, compact: false, imageStrength: 100 },
  change: vi.fn(async () => {}),
  background: null,
  chooseBackground: vi.fn(async () => {}),
  removeBackground: vi.fn(async () => {}),
  reload: vi.fn(),
};

describe("SettingsPanel", () => {
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
  });

  it("occupe la largeur et passe en deux colonnes sur grand écran", async () => {
    routes();
    render(<SettingsPanel appearance={appearance} sources={[]} onChanged={vi.fn()} />);
    const page = screen.getByRole("region", { name: "Réglages" });
    expect(page.className).not.toContain("max-w-2xl");
    expect(page.className).toContain("max-w-screen-2xl");
    const columns = screen.getByTestId("settings-columns");
    expect(columns.className).toContain("xl:columns-2");
    expect(columns.className).toContain("break-inside-avoid");
    expect(within(columns).getByRole("region", { name: "Apparence" })).toBeTruthy();
    await screen.findByLabelText("Actualiser les sources toutes les");
  });

  it("affiche les réglages et enregistre un nouvel intervalle", async () => {
    routes();
    render(<SettingsPanel appearance={appearance} sources={[source]} onChanged={vi.fn()} />);
    const intervalle = await screen.findByLabelText("Actualiser les sources toutes les");
    expect((intervalle as HTMLSelectElement).value).toBe("30");

    fireEvent.change(intervalle, { target: { value: "60" } });
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("update_settings", {
        refreshIntervalMinutes: 60,
        keepReadDays: 30,
        loadImages: true,
        genericUserAgent: false,
      }),
    );
    expect(await screen.findByText("Réglages enregistrés.")).toBeTruthy();
  });

  it("se relit quand un autre ordinateur a changé les réglages", async () => {
    routes();
    const panel = (syncedKey: number) => (
      <SettingsPanel appearance={appearance} sources={[]} onChanged={vi.fn()} syncedKey={syncedKey} />
    );
    const { rerender } = render(panel(0));
    await screen.findByLabelText("Actualiser les sources toutes les");
    const calls = (name: string) => invokeMock.mock.calls.filter(([cmd]) => cmd === name).length;
    const before = ["get_settings", "get_watchlist", "sync_status"].map(calls);
    rerender(panel(0));
    expect(["get_settings", "get_watchlist", "sync_status"].map(calls)).toEqual(before);
    rerender(panel(1));
    // Le panneau de synchronisation, lui, reste ouvert où il en est.
    await waitFor(() =>
      expect(["get_settings", "get_watchlist", "sync_status"].map(calls)).toEqual([before[0] + 1, before[1] + 1, before[2]]),
    );
  });

  it("garde les articles lus pour toujours si on le choisit", async () => {
    routes();
    render(<SettingsPanel appearance={appearance} sources={[]} onChanged={vi.fn()} />);
    fireEvent.change(await screen.findByLabelText("Garder les articles lus"), {
      target: { value: "0" },
    });
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("update_settings", {
        refreshIntervalMinutes: 30,
        keepReadDays: 0,
        loadImages: true,
        genericUserAgent: false,
      }),
    );
  });

  it("règle l'intervalle d'une source, ou le remet au réglage général", async () => {
    routes();
    const onChanged = vi.fn();
    render(
      <SettingsPanel appearance={appearance} sources={[{ ...source, refreshIntervalMinutes: 360 }]} onChanged={onChanged} />,
    );
    const select = screen.getByLabelText("Intervalle de Exemple") as HTMLSelectElement;
    expect(select.value).toBe("360");
    fireEvent.change(select, { target: { value: "15" } });
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    expect(invokeMock).toHaveBeenCalledWith("set_source_interval", { sourceId: 5, minutes: 15 });
    fireEvent.change(select, { target: { value: "" } });
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("set_source_interval", {
        sourceId: 5,
        minutes: null,
      }),
    );
  });

  it("affiche l'erreur d'un réglage refusé", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "get_settings") return { refreshIntervalMinutes: 30, keepReadDays: 30, loadImages: true, genericUserAgent: false };
      if (cmd === "get_watchlist") return { products: [], projects: [], notify: true, missingEcosystems: [] };
    if (cmd === "get_ai_settings") return { provider: "off", ollamaModel: "", hasClaudeKey: false };
      if (cmd === "list_rules" || cmd === "list_categories") return [];
      if (cmd === "sync_status")
        return { folder: null, computer: "Mac", lastAt: null, lastError: null, computers: [] };
      throw "intervalle hors limites (5 minutes à 7 jours)";
    });
    render(<SettingsPanel appearance={appearance} sources={[]} onChanged={vi.fn()} />);
    fireEvent.change(await screen.findByLabelText("Actualiser les sources toutes les"), {
      target: { value: "15" },
    });
    expect((await screen.findByRole("alert")).textContent).toBe(
      "intervalle hors limites (5 minutes à 7 jours)",
    );
  });

  it("affiche la taille de la base", async () => {
    routes();
    render(<SettingsPanel appearance={appearance} sources={[]} onChanged={vi.fn()} />);
    expect(await screen.findByText("Taille de la base : 12,6 Mo.")).toBeTruthy();
  });

  it("peut couper le chargement des images", async () => {
    routes();
    render(<SettingsPanel appearance={appearance} sources={[]} onChanged={vi.fn()} />);
    fireEvent.click(await screen.findByLabelText("Toujours charger les images des articles"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("update_settings", {
        refreshIntervalMinutes: 30,
        keepReadDays: 30,
        loadImages: false,
        genericUserAgent: false,
      }),
    );
  });

  it("peut cacher aux sites le nom de l'application", async () => {
    routes();
    render(<SettingsPanel appearance={appearance} sources={[]} onChanged={vi.fn()} />);
    const choix = await screen.findByLabelText("Ne pas se présenter aux sites comme Tayori");
    expect((choix as HTMLInputElement).checked).toBe(false);
    fireEvent.click(choix);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("update_settings", {
        refreshIntervalMinutes: 30,
        keepReadDays: 30,
        loadImages: true,
        genericUserAgent: true,
      }),
    );
  });
});
