import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { ArticleFeed } from "./ArticleFeed";
import type { Article } from "../services/articles";
import type { Source } from "../services/sources";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

const source: Source = {
  id: 1,
  feedUrl: "https://exemple.fr/feed",
  siteUrl: null,
  title: "Exemple",
  categoryId: null,
  lastFetchedAt: 1,
  lastError: null,
  createdAt: 0,
  refreshIntervalMinutes: null,
  consecutiveFailures: 0,
};

const art = (id: number, isRead = false): Article => ({
  id,
  sourceId: 1,
  guid: null,
  url: `https://exemple.fr/${id}`,
  title: `Article ${id}`,
  summary: `Résumé ${id}`,
  author: null,
  publishedAt: null,
  receivedAt: 1_765_000_000,
  isRead,
  isKept: false,
  sortAt: 1_765_000_000 - id,
});

function routes(articles: Article[]) {
  invokeMock.mockImplementation(async (cmd: string) => {
    if (cmd === "list_articles") return articles;
    if (cmd === "open_article" || cmd === "set_article_read") return true;
    if (cmd === "mark_all_read") return articles.length;
    throw new Error(`commande inattendue : ${cmd}`);
  });
}

function setup(props: Partial<Parameters<typeof ArticleFeed>[0]> = {}) {
  const onReadChanged = vi.fn();
  render(
    <ArticleFeed
      scope={{ kind: "all" }}
      title="Tous les articles"
      sources={[source]}
      reloadKey={0}
      onReadChanged={onReadChanged}
      {...props}
    />,
  );
  return onReadChanged;
}

describe("ArticleFeed", () => {
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
  });

  it("charge la première page de toutes les sources", async () => {
    routes([art(1), art(2)]);
    setup();
    expect(await screen.findByText("Article 1")).toBeTruthy();
    expect(screen.getAllByText("Exemple").length).toBeGreaterThan(0);
    expect(invokeMock).toHaveBeenCalledWith("list_articles", {
      scope: { kind: "all" },
      unreadOnly: false,
      before: null,
      limit: 200,
    });
  });

  it("ouvrir un article passe par Rust et le marque lu", async () => {
    routes([art(7)]);
    const onReadChanged = setup();
    fireEvent.click(await screen.findByText("Article 7"));
    await waitFor(() => expect(onReadChanged).toHaveBeenCalled());
    expect(invokeMock).toHaveBeenCalledWith("open_article", { id: 7 });
    expect(screen.queryByLabelText("non lu")).toBeNull();
  });

  it("m bascule lu / non lu", async () => {
    routes([art(3)]);
    setup();
    await screen.findByText("Article 3");
    fireEvent.keyDown(window, { key: "m" });
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("set_article_read", { id: 3, read: true }),
    );
  });

  it("le filtre « non lus seulement » est transmis à Rust", async () => {
    routes([art(1)]);
    setup();
    await screen.findByText("Article 1");
    fireEvent.click(screen.getByLabelText("Non lus seulement"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith(
        "list_articles",
        expect.objectContaining({ unreadOnly: true }),
      ),
    );
  });

  it("tout marquer comme lu pour la source affichée", async () => {
    routes([art(1), art(2)]);
    const onReadChanged = setup({ scope: { kind: "source", id: 1 }, title: "Exemple" });
    await screen.findByText("Article 1");
    fireEvent.click(screen.getByRole("button", { name: "Tout marquer comme lu" }));
    await waitFor(() => expect(onReadChanged).toHaveBeenCalled());
    expect(invokeMock).toHaveBeenCalledWith("mark_all_read", { scope: { kind: "source", id: 1 } });
    expect(screen.queryAllByLabelText("non lu")).toHaveLength(0);
  });

  it("états vides", async () => {
    routes([]);
    setup();
    expect(await screen.findByText(/Aucun article pour l'instant/)).toBeTruthy();
    fireEvent.click(screen.getByLabelText("Non lus seulement"));
    expect(await screen.findByText("Aucune nouveauté : tout est lu.")).toBeTruthy();
  });

  it("signale une source en erreur et une erreur de chargement", async () => {
    invokeMock.mockRejectedValue("la base est indisponible : relancez l'application");
    setup({ scope: { kind: "source", id: 1 }, sources: [{ ...source, lastError: "délai dépassé" }] });
    expect(await screen.findByText(/Dernière actualisation en échec : délai dépassé/)).toBeTruthy();
    expect((await screen.findByRole("alert")).textContent).toContain("base est indisponible");
  });

  it("une erreur d'ouverture est affichée", async () => {
    routes([art(1)]);
    setup();
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "open_article") throw "seules les adresses http et https sont ouvertes";
      return [art(1)];
    });
    fireEvent.click(await screen.findByText("Article 1"));
    expect((await screen.findByRole("alert")).textContent).toBe(
      "seules les adresses http et https sont ouvertes",
    );
  });
});
