import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import App from "./App";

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
        },
      ];
    if (cmd === "unread_counts") return { total: 4, bySource: [{ sourceId: 1, count: 4 }] };
    if (cmd === "list_articles") return [];
    if (cmd === "list_categories") return [];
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
});
