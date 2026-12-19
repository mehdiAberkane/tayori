import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { HighlightsView } from "./HighlightsView";
import type { HighlightEntry } from "../services/highlights";
import type { Source } from "../services/sources";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

const entry = (
  id: number,
  articleId: number,
  quote: string,
  note = "",
): HighlightEntry => ({
  id,
  articleId,
  quote,
  note,
  createdAt: 1_765_000_000,
  articleTitle: `Article ${articleId}`,
  articleUrl: articleId === 1 ? "https://exemple.fr/1" : null,
  sourceId: 1,
});

const sources = [{ id: 1, title: "Blog" }] as Source[];

function setup(
  list: HighlightEntry[],
  overrides: Record<string, () => unknown> = {},
) {
  invokeMock.mockImplementation(async (cmd: string) => {
    if (overrides[cmd]) return overrides[cmd]();
    if (cmd === "list_highlights") return list;
    if (
      cmd === "delete_highlight" ||
      cmd === "export_highlights" ||
      cmd === "open_article"
    )
      return true;
    throw new Error(`commande inattendue : ${cmd}`);
  });
  render(<HighlightsView sources={sources} />);
}

describe("HighlightsView", () => {
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
  });

  it("groupe les surlignages par article, efface, exporte et ouvre l'original", async () => {
    setup([
      entry(3, 1, "Premier", "ma note"),
      entry(2, 2, "Autre"),
      entry(1, 1, "Deuxième"),
    ]);
    const titles = (await screen.findAllByRole("heading", { level: 3 })).map(
      (h) => h.textContent,
    );
    expect(titles).toEqual(["Article 1", "Article 2"]);
    expect(screen.getByText("ma note")).toBeTruthy();
    expect(screen.getAllByText("Blog")).toHaveLength(2);

    fireEvent.click(screen.getByRole("button", { name: "Effacer « Autre »" }));
    await waitFor(() => expect(screen.queryByText("Article 2")).toBeNull());
    expect(invokeMock).toHaveBeenCalledWith("delete_highlight", { id: 2 });

    fireEvent.click(
      screen.getByRole("button", { name: "Exporter en Markdown" }),
    );
    expect(await screen.findByText("Surlignages exportés.")).toBeTruthy();
    expect(invokeMock).toHaveBeenCalledWith(
      "export_highlights",
      expect.objectContaining({ utcOffset: expect.any(Number) }),
    );

    fireEvent.click(
      screen.getByRole("button", { name: "Ouvrir l'article d'origine" }),
    );
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("open_article", { id: 1 }),
    );
  });

  it("dit quand il n'y a rien, et montre une erreur", async () => {
    setup([]);
    expect(await screen.findByText(/Aucun surlignage/)).toBeTruthy();
    expect(
      screen.queryByRole("button", { name: "Exporter en Markdown" }),
    ).toBeNull();
    cleanup();
    setup([], {
      list_highlights: () => {
        throw "base indisponible";
      },
    });
    expect((await screen.findByRole("alert")).textContent).toContain(
      "base indisponible",
    );
  });
});
