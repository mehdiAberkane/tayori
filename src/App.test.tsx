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

  it("liste les sources suivies et propose d'en ajouter", async () => {
    render(<App />);
    expect(await screen.findByText("Exemple")).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Ajouter une source" })).toBeTruthy();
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
