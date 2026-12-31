import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import App from "./App";
import type { RefreshEvent } from "./services/settings";

// Événements « refresh » envoyés par Rust : le test les déclenche lui-même.
const listeners: ((e: { payload: RefreshEvent }) => void)[] = [];
// Changements reçus d'un autre ordinateur.
const synced: ((e: { payload: boolean }) => void)[] = [];
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (name: string, handler: (e: { payload: RefreshEvent }) => void) => {
    if (name === "synced") {
      synced.push(handler as unknown as (e: { payload: boolean }) => void);
      return () => {
        synced.splice(synced.indexOf(handler as unknown as (e: { payload: boolean }) => void), 1);
      };
    }
    listeners.push(handler);
    return () => {
      listeners.splice(listeners.indexOf(handler), 1);
    };
  }),
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (cmd: string) => {
    if (cmd === "get_app_info") return { name: "Tayori", version: "0.1.0" };
    if (cmd === "list_sources")
      return [
        {
          id: 1,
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
        },
      ];
    if (cmd === "unread_counts") return { total: 4, bySource: [{ sourceId: 1, count: 4 }], kept: 0 };
    if (cmd === "list_articles") return [];
    if (cmd === "list_categories") return [];
    if (cmd === "set_online") return null;
    if (cmd === "get_appearance") return { palette: "sakura", mode: "dark", compact: true, imageStrength: 100 };
    if (cmd === "get_agenda")
      return { enabled: false, fetchedAt: null, error: null, releases: [], reminders: [] };
    if (cmd === "get_digests")
      return {
        provider: "ollama",
        topics: 1,
        running: null,
        error: null,
        digests: [
          {
            day: "2026-12-14",
            categoryId: null,
            category: null,
            writtenAt: 0,
            provider: "ollama",
            text: "- Voilà.",
            articles: 1,
            unread: 1,
          },
        ],
      };
    if (cmd === "get_settings") return { refreshIntervalMinutes: 30, keepReadDays: 30, loadImages: true, genericUserAgent: false };
    if (cmd === "refresh_all_sources")
      return {
        sources: [{ sourceId: 1, status: "failed", error: "délai dépassé" }],
        newArticles: 3,
        failed: 1,
      };
    throw new Error(`commande inattendue : ${cmd}`);
  }),
}));

describe("App", () => {
  afterEach(() => {
    cleanup();
    listeners.length = 0;
    synced.length = 0;
    vi.clearAllMocks();
  });

  it("affiche le nom de l'application", () => {
    render(<App />);
    expect(screen.getByRole("heading", { name: "Tayori" })).toBeTruthy();
  });

  it("affiche la version lue côté Rust", async () => {
    render(<App />);
    expect((await screen.findByTestId("version")).textContent).toBe("v0.1.0");
  });

  it("liste les sources avec leurs non lus et affiche le fil", async () => {
    render(<App />);
    expect(await screen.findByText("Exemple")).toBeTruthy();
    expect(await screen.findAllByLabelText("4 non lus")).toHaveLength(2);
    expect(screen.getByRole("heading", { name: "Tous les articles" })).toBeTruthy();
  });

  it("ouvre le formulaire d'ajout depuis la colonne de gauche", async () => {
    render(<App />);
    await screen.findByText("Exemple");
    fireEvent.click(screen.getByRole("button", { name: "+ Ajouter une source" }));
    expect(screen.getByRole("heading", { name: "Ajouter une source" })).toBeTruthy();
  });

  it("choisir une source filtre le fil", async () => {
    render(<App />);
    fireEvent.click(await screen.findByText("Exemple"));
    expect(await screen.findByRole("heading", { name: "Exemple" })).toBeTruthy();
  });

  it("actualise toutes les sources et résume le résultat", async () => {
    render(<App />);
    await screen.findByText("Exemple");
    fireEvent.click(screen.getByRole("button", { name: "Tout actualiser" }));
    expect(
      await screen.findByText("Actualisé : 3 nouveaux articles, 1 source en erreur."),
    ).toBeTruthy();
  });

  it("montre l'actualisation en arrière-plan puis recharge les sources", async () => {
    render(<App />);
    await screen.findByText("Exemple");
    await waitFor(() => expect(listeners.length).toBe(1));
    const appels = () =>
      vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "list_sources").length;
    const avant = appels();

    act(() => listeners[0]({ payload: { kind: "started", sources: 2 } }));
    expect(screen.getByText("Actualisation en cours…")).toBeTruthy();

    act(() =>
      listeners[0]({
        payload: { kind: "finished", at: 0, report: { sources: [], newArticles: 0, failed: 0 } },
      }),
    );
    expect(screen.queryByText("Actualisation en cours…")).toBeNull();
    await waitFor(() => expect(appels()).toBeGreaterThan(avant));
  });

  it("recharge les sources quand un autre ordinateur les a changées", async () => {
    render(<App />);
    await screen.findByText("Exemple");
    await waitFor(() => expect(synced.length).toBe(1));
    const appels = () =>
      vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "list_sources").length;
    const avant = appels();
    act(() => synced[0]({ payload: true }));
    await waitFor(() => expect(appels()).toBeGreaterThan(avant));
  });

  it("un passage sans nouveauté ne recharge pas le fil", async () => {
    render(<App />);
    await screen.findByText("Exemple");
    await waitFor(() => expect(listeners.length).toBe(1));
    const articles = () =>
      vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "list_articles").length;
    await waitFor(() => expect(articles()).toBeGreaterThan(0));
    const avant = articles();

    act(() =>
      listeners[0]({
        payload: { kind: "finished", at: 0, report: { sources: [], newArticles: 0, failed: 0 } },
      }),
    );
    await new Promise((r) => setTimeout(r, 20));
    expect(articles()).toBe(avant);

    // Avec des nouveautés : le fil regarde, sans se remettre en chargement.
    act(() =>
      listeners[0]({
        payload: { kind: "finished", at: 0, report: { sources: [], newArticles: 2, failed: 0 } },
      }),
    );
    expect(screen.queryByText("Chargement…")).toBeNull();
    await waitFor(() => expect(articles()).toBe(avant + 1));
  });

  it("hors ligne, l'actualisation est en pause et Rust est prévenu", async () => {
    const onLine = vi.spyOn(navigator, "onLine", "get").mockReturnValue(false);
    render(<App />);
    expect(await screen.findByText("Hors ligne : actualisation en pause.")).toBeTruthy();
    expect(invoke).toHaveBeenCalledWith("set_online", { online: false });

    onLine.mockReturnValue(true);
    act(() => {
      window.dispatchEvent(new Event("online"));
    });
    expect(invoke).toHaveBeenCalledWith("set_online", { online: true });
    expect(screen.queryByText("Hors ligne : actualisation en pause.")).toBeNull();
    onLine.mockRestore();
  });

  it("ouvre les réglages", async () => {
    render(<App />);
    await screen.findByText("Exemple");
    fireEvent.click(screen.getByRole("button", { name: "Réglages" }));
    expect(await screen.findByRole("heading", { name: "Réglages" })).toBeTruthy();
  });

  it("ouvre le résumé du jour, puis revient au fil", async () => {
    render(<App />);
    await screen.findByText("Exemple");
    const entry = screen.getByRole("button", { name: "Résumé du jour" });
    fireEvent.click(entry);
    expect(await screen.findByRole("heading", { name: "Résumé du jour" })).toBeTruthy();
    expect(entry.getAttribute("aria-current")).toBe("true");
    fireEvent.click(screen.getByRole("button", { name: "Voir les articles de Sans catégorie" }));
    expect(await screen.findByRole("heading", { name: "Sans catégorie" })).toBeTruthy();
    expect(entry.getAttribute("aria-current")).toBeNull();
  });

  it("applique l'apparence enregistrée", async () => {
    render(<App />);
    await waitFor(() =>
      expect(document.documentElement.dataset).toMatchObject({ palette: "sakura", theme: "dark" }),
    );
  });

  it("ouvre l'agenda", async () => {
    render(<App />);
    await screen.findByText("Exemple");
    fireEvent.click(screen.getByRole("button", { name: "Agenda" }));
    expect(await screen.findByRole("button", { name: "Activer l'agenda" })).toBeTruthy();
  });

  it("ignore des compteurs arrivés après de plus récents", async () => {
    const base = vi.mocked(invoke).getMockImplementation()!;
    const answers: ((total: number) => void)[] = [];
    vi.mocked(invoke).mockImplementation((cmd, args) =>
      cmd === "unread_counts"
        ? new Promise((resolve) => {
            answers.push((total) =>
              resolve({ total, bySource: [{ sourceId: 1, count: total }], kept: 0 }),
            );
          })
        : base(cmd, args),
    );
    try {
      render(<App />);
      await waitFor(() => expect(listeners).toHaveLength(1));
      await screen.findByRole("button", { name: /^Exemple/ });
      await act(async () =>
        listeners[0]({
          payload: { kind: "finished", at: 0, report: { sources: [], newArticles: 0, failed: 0 } },
        }),
      );
      await waitFor(() => expect(answers.length).toBeGreaterThan(1));
      await act(async () => answers[answers.length - 1](73));
      await act(async () => answers.slice(0, -1).forEach((answer) => answer(91)));
      expect(screen.queryAllByText("73").length).toBeGreaterThan(0);
      expect(screen.queryAllByText("91")).toHaveLength(0);
    } finally {
      vi.mocked(invoke).mockImplementation(base);
    }
  });
});
