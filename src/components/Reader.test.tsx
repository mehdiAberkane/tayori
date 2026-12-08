import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { Reader } from "./Reader";
import type { ArticleView, ReaderNode } from "../services/reader";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

const PNG = "data:image/png;base64,iVBORw0KGgo=";

function view(content: ReaderNode[], over: Partial<ArticleView> = {}): ArticleView {
  return {
    article: {
      id: 9,
      sourceId: 1,
      guid: null,
      url: "https://exemple.fr/billet",
      title: "Un billet",
      summary: "Résumé du billet",
      author: "Autrice",
      publishedAt: null,
      receivedAt: 1_765_000_000,
      isRead: true,
      isKept: false,
      sortAt: 1_765_000_000,
    },
    content,
    loadImages: true,
    ...over,
  };
}

const el = (tag: string, ...children: ReaderNode[]): ReaderNode => ({
  type: "element",
  tag,
  children,
});
const t = (text: string): ReaderNode => ({ type: "text", text });

function setup(v: ArticleView) {
  const onClose = vi.fn();
  const r = render(<Reader view={v} sourceName="Exemple" onClose={onClose} />);
  return { ...r, onClose };
}

describe("Reader", () => {
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
  });

  it("affiche titre, source, auteur et le contenu structuré (code compris)", () => {
    const { container } = setup(
      view([
        el("h2", t("Intertitre")),
        el("p", t("Du "), el("strong", t("gras")), t(" et "), el("code", t("cargo test"))),
        el("pre", el("code", t("fn main() {\n    println!(\"<b>\");\n}"))),
        el("ul", el("li", t("un")), el("li", t("deux"))),
      ]),
    );
    expect(screen.getByRole("heading", { name: "Un billet" })).toBeTruthy();
    expect(screen.getByText(/Exemple · Autrice/)).toBeTruthy();
    expect(container.querySelector(".reader-content h2")?.textContent).toBe("Intertitre");
    expect(container.querySelector("strong")?.textContent).toBe("gras");
    expect(container.querySelector("pre code")?.textContent).toContain('println!("<b>");');
    expect(container.querySelectorAll("li")).toHaveLength(2);
    expect(container.querySelector("b")).toBeNull();
  });

  it("une balise hors liste blanche n'est jamais créée", () => {
    const { container } = setup(
      view([
        el("script", t("alert(1)")),
        el("iframe", t("cadre")),
        el("img", t("x")),
        el("style", t("body{}")),
      ]),
    );
    expect(container.querySelector("script, iframe, style, img")).toBeNull();
  });

  it("un texte contenant du HTML reste du texte", () => {
    const { container } = setup(view([el("p", t("<img src=x onerror=alert(1)>"))]));
    expect(screen.getByText("<img src=x onerror=alert(1)>")).toBeTruthy();
    expect(container.querySelector("img")).toBeNull();
  });

  it("un lien montre son adresse et s'ouvre par Rust, jamais dans la fenêtre", async () => {
    invokeMock.mockResolvedValue(undefined);
    setup(
      view([
        el("p", { type: "link", index: 2, href: "https://exemple.fr/doc", children: [t("la doc")] }),
      ]),
    );
    const lien = screen.getByText("la doc").closest("a")!;
    expect(lien.getAttribute("title")).toBe("https://exemple.fr/doc");
    const click = new MouseEvent("click", { bubbles: true, cancelable: true });
    lien.dispatchEvent(click);
    expect(click.defaultPrevented).toBe(true);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("open_article_link", { articleId: 9, index: 2 }),
    );
  });

  it("un lien non http(s) n'a pas d'adresse cliquable", () => {
    setup(
      view([{ type: "link", index: 0, href: "javascript:alert(1)", children: [t("piège")] }]),
    );
    expect(screen.getByText("piège").closest("a")!.getAttribute("href")).toBeNull();
  });

  it("les images sont chargées par Rust et affichées en data:", async () => {
    invokeMock.mockResolvedValue(PNG);
    setup(view([{ type: "image", index: 0, alt: "Schéma" }]));
    const img = (await screen.findByAltText("Schéma")) as HTMLImageElement;
    expect(img.getAttribute("src")).toBe(PNG);
    expect(invokeMock).toHaveBeenCalledWith("load_article_image", { articleId: 9, index: 0 });
  });

  it("une réponse qui n'est pas une image data: est ignorée", async () => {
    invokeMock.mockResolvedValue("https://evil.fr/pixel.gif");
    setup(view([{ type: "image", index: 0, alt: "Pixel" }]));
    await waitFor(() => expect(invokeMock).toHaveBeenCalled());
    expect(screen.queryByAltText("Pixel")).toBeNull();
  });

  it("images désactivées : aucune requête, un texte à la place", () => {
    setup(view([{ type: "image", index: 0, alt: "Photo" }], { loadImages: false }));
    expect(screen.getByText("Image non chargée : Photo")).toBeTruthy();
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("sans contenu, le résumé est affiché ; le bouton ouvre l'article d'origine", async () => {
    invokeMock.mockResolvedValue(undefined);
    setup(view([]));
    expect(screen.getByText("Résumé du billet")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Ouvrir l'article d'origine" }));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("open_article", { id: 9 }));
  });

  it("se ferme", () => {
    const { onClose } = setup(view([]));
    fireEvent.click(screen.getByRole("button", { name: "Fermer le lecteur" }));
    expect(onClose).toHaveBeenCalled();
  });
});
