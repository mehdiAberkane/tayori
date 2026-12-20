import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import {
  ArticleList,
  CARD_IMAGE_HEIGHT,
  CARD_TEXT_HEIGHT,
} from "./ArticleList";
import type { Article } from "../services/articles";
import { clearThumbnails } from "../services/cards";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

/** Une image PNG telle que Rust la rend : longueur du type, type, octets. */
function packed(): ArrayBuffer {
  const type = new TextEncoder().encode("image/png");
  const body = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3]);
  const out = new Uint8Array(1 + type.length + body.length);
  out[0] = type.length;
  out.set(type, 1);
  out.set(body, 1 + type.length);
  return out.buffer;
}

const article = (id: number, over: Partial<Article> = {}): Article => ({
  id,
  sourceId: 1,
  guid: null,
  url: null,
  title: `Article ${id}`,
  summary: "Un résumé qu'on ne montre pas",
  author: null,
  publishedAt: null,
  receivedAt: 1_765_000_000,
  isRead: false,
  isKept: false,
  sortAt: 1_765_000_000 - id,
  ...over,
});

function setup(articles: Article[]) {
  const onOpen = vi.fn();
  render(
    <ArticleList
      articles={articles}
      sourceNames={new Map([[1, "Blog"]])}
      hasMore={false}
      showSource
      cards
      onLoadMore={vi.fn()}
      onOpen={onOpen}
      onToggleRead={vi.fn()}
    />,
  );
  return onOpen;
}

describe("ArticleList en cartes", () => {
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
    clearThumbnails();
  });

  it("montre l'image et le titre en gros, sans résumé, et une carte sans image reste courte", async () => {
    vi.stubGlobal("URL", {
      ...URL,
      createObjectURL: () => "blob:vignette",
      revokeObjectURL: vi.fn(),
    });
    invokeMock.mockResolvedValue(packed());
    const onOpen = setup([article(1, { hasImage: true }), article(2)]);
    const [first, second] = screen.getAllByRole("option");
    expect(first.style.height).toBe(`${CARD_IMAGE_HEIGHT}px`);
    expect(second.style.top).toBe(`${CARD_IMAGE_HEIGHT}px`);
    expect(second.style.height).toBe(`${CARD_TEXT_HEIGHT}px`);
    expect(screen.queryByText("Un résumé qu'on ne montre pas")).toBeNull();
    expect(screen.getAllByText("Blog")).toHaveLength(2);

    await waitFor(() =>
      expect(first.querySelector("img")?.getAttribute("src")).toBe(
        "blob:vignette",
      ),
    );
    expect(invokeMock).toHaveBeenCalledTimes(1);
    expect(invokeMock).toHaveBeenCalledWith("load_article_thumbnail", {
      id: 1,
    });
    expect(second.querySelector("img")).toBeNull();

    fireEvent.click(screen.getByText("Article 2"));
    expect(onOpen).toHaveBeenCalledWith(expect.objectContaining({ id: 2 }));
    vi.unstubAllGlobals();
  });

  it("ne demande que les vignettes proches de l'écran, et le dit quand une image manque", async () => {
    invokeMock.mockRejectedValue("image indisponible");
    setup(
      Array.from({ length: 50 }, (_, i) => article(i + 1, { hasImage: true })),
    );
    expect(await screen.findAllByText("Image indisponible")).not.toHaveLength(
      0,
    );
    // 720 px visibles : trois cartes, plus deux en avance.
    expect(invokeMock.mock.calls.length).toBeLessThanOrEqual(5);
    // j descend d'une carte : la liste suit sans se perdre.
    fireEvent.keyDown(window, { key: "j" });
    expect(screen.getAllByRole("option")[1].getAttribute("aria-selected")).toBe(
      "true",
    );
  });
});
