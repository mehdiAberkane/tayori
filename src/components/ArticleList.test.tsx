import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Profiler } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ArticleList, COMPACT_ROW_HEIGHT, ROW_HEIGHT } from "./ArticleList";
import type { Article } from "../services/articles";

function article(id: number, over: Partial<Article> = {}): Article {
  return {
    id,
    sourceId: 1,
    guid: null,
    url: `https://exemple.fr/${id}`,
    title: `Article ${id}`,
    summary: null,
    author: null,
    publishedAt: null,
    receivedAt: 1_765_000_000,
    isRead: false,
    isKept: false,
    sortAt: 1_765_000_000 - id,
    ...over,
  };
}

const many = (n: number) => Array.from({ length: n }, (_, i) => article(i + 1));
const names = new Map([[1, "Exemple"]]);

function setup(articles: Article[], props: Partial<Parameters<typeof ArticleList>[0]> = {}) {
  const handlers = {
    onLoadMore: vi.fn(),
    onOpen: vi.fn(),
    onToggleRead: vi.fn(),
  };
  render(
    <ArticleList
      articles={articles}
      sourceNames={names}
      hasMore={false}
      showSource
      {...handlers}
      {...props}
    />,
  );
  return handlers;
}

describe("ArticleList", () => {
  afterEach(cleanup);

  it("inscrit l'écouteur clavier une fois, et les touches voient le dernier rendu", () => {
    const add = vi.spyOn(window, "addEventListener");
    const handlers = { onLoadMore: vi.fn(), onOpen: vi.fn(), onToggleRead: vi.fn() };
    const props = { sourceNames: names, hasMore: false, showSource: true, ...handlers };
    const { rerender } = render(<ArticleList articles={many(3)} {...props} />);
    rerender(<ArticleList articles={many(5)} {...props} />);
    fireEvent.keyDown(window, { key: "ArrowDown" });
    rerender(<ArticleList articles={many(5)} {...props} />);
    const keydown = add.mock.calls.filter(([type]) => type === "keydown");
    expect(keydown).toHaveLength(1);
    fireEvent.keyDown(window, { key: "Enter" });
    expect(handlers.onOpen).toHaveBeenCalledWith(expect.objectContaining({ id: 2 }));
    add.mockRestore();
  });

  it("ne refait pas la liste tant que la première ligne ne change pas", () => {
    const onRender = vi.fn();
    render(
      <Profiler id="liste" onRender={onRender}>
        <ArticleList
          articles={many(10_000)}
          sourceNames={names}
          hasMore={false}
          showSource
          onLoadMore={vi.fn()}
          onOpen={vi.fn()}
          onToggleRead={vi.fn()}
        />
      </Profiler>,
    );
    const list = screen.getByRole("listbox");
    const scroll = (top: number) => {
      list.scrollTop = top;
      fireEvent.scroll(list);
    };
    const renders = onRender.mock.calls.length;
    scroll(ROW_HEIGHT / 3);
    scroll(ROW_HEIGHT - 1);
    expect(onRender.mock.calls.length).toBe(renders);
    scroll(ROW_HEIGHT * 40);
    expect(onRender.mock.calls.length).toBeGreaterThan(renders);
    expect(screen.getAllByRole("option")[0].textContent).not.toContain("Article 1 ");
  });

  it("avec 10 000 articles, seules quelques lignes sont dans la page", () => {
    setup(many(10_000));
    const rows = screen.getAllByRole("option");
    expect(rows.length).toBeLessThan(40);
    expect(rows[0].textContent).toContain("Article 1");
  });

  it("compacte, elle montre plus de lignes, sans résumé", () => {
    const articles = many(10_000).map((a) => ({ ...a, summary: "Un résumé" }));
    articles[1].watched = ["rust"];
    setup(articles, { compact: true });
    expect(screen.queryByText("Un résumé")).toBeNull();
    const rows = screen.getAllByRole("option");
    expect(rows[1].style.top).toBe(`${COMPACT_ROW_HEIGHT}px`);
    expect(rows[0].textContent).toContain("Exemple");
    // Une ligne n'a la place que de la source ou du mot-clé.
    expect(rows[1].textContent).toContain("« rust »");
    expect(rows[1].textContent).not.toContain("Exemple");
    const list = screen.getByRole("listbox", { name: "Articles" });
    fireEvent.scroll(list, { target: { scrollTop: 5_000 * COMPACT_ROW_HEIGHT } });
    expect(screen.getByText("Article 5001")).toBeTruthy();
  });

  it("le défilement affiche les lignes de la zone visible", () => {
    setup(many(10_000));
    const list = screen.getByRole("listbox", { name: "Articles" });
    fireEvent.scroll(list, { target: { scrollTop: 5_000 * ROW_HEIGHT } });
    expect(screen.getByText("Article 5001")).toBeTruthy();
    expect(screen.queryByText("Article 1")).toBeNull();
    expect(screen.getAllByRole("option").length).toBeLessThan(40);
  });

  it("demande la page suivante à l'approche de la fin", () => {
    const { onLoadMore } = setup(many(20), { hasMore: true });
    expect(onLoadMore).toHaveBeenCalled();
  });

  it("affiche le HTML et les scripts d'un flux comme du texte", () => {
    setup([
      article(1, {
        title: "<img src=x onerror=alert(1)>Titre",
        summary: "<script>alert('x')</script>résumé",
      }),
    ]);
    expect(screen.getByText("<img src=x onerror=alert(1)>Titre")).toBeTruthy();
    expect(screen.getByText("<script>alert('x')</script>résumé")).toBeTruthy();
    expect(document.querySelector("img, script")).toBeNull();
  });

  it("se pilote au clavier : j / k, Entrée, m", () => {
    const { onOpen, onToggleRead } = setup(many(5));
    const selected = () => screen.getByRole("option", { selected: true }).textContent;

    expect(selected()).toContain("Article 1");
    fireEvent.keyDown(window, { key: "j" });
    fireEvent.keyDown(window, { key: "j" });
    expect(selected()).toContain("Article 3");
    fireEvent.keyDown(window, { key: "k" });
    expect(selected()).toContain("Article 2");

    fireEvent.keyDown(window, { key: "Enter" });
    expect(onOpen).toHaveBeenCalledWith(expect.objectContaining({ id: 2 }));
    fireEvent.keyDown(window, { key: "m" });
    expect(onToggleRead).toHaveBeenCalledWith(expect.objectContaining({ id: 2 }));
  });

  it("ne réagit pas aux touches tapées dans un champ", () => {
    const { onToggleRead } = setup(many(3));
    const input = document.createElement("input");
    document.body.appendChild(input);
    fireEvent.keyDown(input, { key: "m" });
    expect(onToggleRead).not.toHaveBeenCalled();
    input.remove();
  });

  it("un clic ouvre l'article", () => {
    const { onOpen } = setup(many(3));
    fireEvent.click(screen.getByText("Article 3"));
    expect(onOpen).toHaveBeenCalledWith(expect.objectContaining({ id: 3 }));
  });

  it("distingue lus et non lus", () => {
    setup([article(1), article(2, { isRead: true })]);
    expect(screen.getAllByLabelText("non lu")).toHaveLength(1);
  });

  it("met en avant un article qui contient un mot-clé suivi", () => {
    setup([article(1, { watched: ["CVE", "<b>Tauri</b>"] }), article(2)]);
    const row = document.getElementById("article-1")!;
    expect(row.dataset.watched).toBe("true");
    // Le mot-clé est affiché comme du texte.
    expect(screen.getByText("« CVE » « <b>Tauri</b> »")).toBeTruthy();
    expect(row.querySelector("b")).toBeNull();
    expect(document.getElementById("article-2")!.dataset.watched).toBeUndefined();
  });

  it("replie un article masqué, qui s'ouvre toujours", () => {
    const handlers = setup([article(1, { mutedBy: "sponsorisé", summary: "Résumé caché" })]);
    expect(screen.getByText("Masqué (« sponsorisé ») · Exemple")).toBeTruthy();
    expect(screen.queryByText("Article 1")).toBeNull();
    expect(screen.queryByText("Résumé caché")).toBeNull();
    fireEvent.click(document.getElementById("article-1")!);
    expect(handlers.onOpen).toHaveBeenCalledWith(expect.objectContaining({ id: 1 }));
  });
});
