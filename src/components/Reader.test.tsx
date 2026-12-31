import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { Reader } from "./Reader";
import type { ArticleView, ReaderNode } from "../services/reader";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

/** Image comme Rust la rend : longueur du type, type, octets. */
function packed(type: string, body: number[]): ArrayBuffer {
  const head = new TextEncoder().encode(type);
  return new Uint8Array([head.length, ...head, ...body]).buffer;
}
const PNG = packed("image/png", [0x89, 0x50, 0x4e, 0x47]);
const BLOB_URL = "blob:tayori/image";
const created: Blob[] = [];
const revoked: string[] = [];
URL.createObjectURL = (blob: Blob) => {
  created.push(blob);
  return BLOB_URL;
};
URL.revokeObjectURL = (url: string) => {
  revoked.push(url);
};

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
    summarizer: null,
    ...over,
  };
}

const el = (tag: string, ...children: ReaderNode[]): ReaderNode => ({
  type: "element",
  tag,
  children,
});
const t = (text: string): ReaderNode => ({ type: "text", text });

/** Zone visible simulée : rien n'y entre tant que `show` n'est pas appelé. */
const observed = new Map<Element, IntersectionObserverCallback>();
class FakeObserver {
  private readonly callback: IntersectionObserverCallback;
  private readonly targets = new Set<Element>();
  constructor(callback: IntersectionObserverCallback) {
    this.callback = callback;
  }
  observe(el: Element) {
    this.targets.add(el);
    observed.set(el, this.callback);
  }
  disconnect() {
    this.targets.forEach((el) => observed.delete(el));
  }
}
function show(text: string | RegExp) {
  const el = screen.getByText(text);
  const entry = { isIntersecting: true, target: el } as unknown as IntersectionObserverEntry;
  act(() => observed.get(el)?.([entry], {} as IntersectionObserver));
}

function setup(v: ArticleView) {
  const onClose = vi.fn();
  const r = render(<Reader view={v} sourceName="Exemple" onClose={onClose} />);
  return { ...r, onClose };
}

describe("Reader", () => {
  beforeEach(() => {
    vi.stubGlobal("IntersectionObserver", FakeObserver);
  });
  afterEach(() => {
    cleanup();
    observed.clear();
    vi.unstubAllGlobals();
    invokeMock.mockReset();
  });

  it("note le suivi d'un avis qui touche mes produits, et seulement celui-là", () => {
    const onTriage = vi.fn();
    const avis = view([], {});
    avis.article = { ...avis.article, products: ["OpenSSL"], triage: "not_affected" };
    render(<Reader view={avis} sourceName="Blog" onClose={vi.fn()} onTriage={onTriage} />);
    const pressed = (name: string) =>
      screen.getByRole("button", { name }).getAttribute("aria-pressed");
    expect([pressed("À traiter"), pressed("Corrigé"), pressed("Non concerné")]).toEqual([
      "false",
      "false",
      "true",
    ]);
    fireEvent.click(screen.getByRole("button", { name: "À traiter" }));
    expect(onTriage).toHaveBeenCalledWith(null);
    cleanup();
    render(<Reader view={view([])} sourceName="Blog" onClose={vi.fn()} onTriage={onTriage} />);
    expect(screen.queryByRole("group", { name: "Suivi de l'avis" })).toBeNull();
  });

  it("surligne la sélection avec une note, la marque dans le texte et l'efface", async () => {
    invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "add_highlight") {
        const a = args as { articleId: number; quote: string; note: string };
        return { id: 4, articleId: a.articleId, quote: a.quote, note: a.note.trim(), createdAt: 0 };
      }
      if (cmd === "set_highlight_note" || cmd === "delete_highlight") return true;
      throw new Error(`commande inattendue : ${cmd}`);
    });
    render(
      <Reader view={view([el("p", t("Début. Le passage clé du billet. Fin."))])} sourceName="Blog" onClose={vi.fn()} />,
    );
    // Rien de sélectionné : on le dit.
    fireEvent.click(screen.getByRole("button", { name: "Surligner" }));
    expect(screen.getByRole("alert").textContent).toContain("Sélectionnez d'abord");

    const text = screen.getByText(/Le passage clé/).firstChild!;
    const range = document.createRange();
    range.setStart(text, 7);
    range.setEnd(text, 31);
    window.getSelection()!.removeAllRanges();
    window.getSelection()!.addRange(range);
    fireEvent.click(screen.getByRole("button", { name: "Surligner" }));
    const form = screen.getByRole("form", { name: "Nouveau surlignage" });
    fireEvent.change(within(form).getByLabelText("Note"), { target: { value: " à relire " } });
    fireEvent.click(within(form).getByRole("button", { name: "Surligner" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("add_highlight", {
        articleId: 9,
        quote: "Le passage clé du billet",
        note: " à relire ",
      }),
    );
    const mark = await screen.findByText("Le passage clé du billet", { selector: "mark" });
    expect(mark).toBeTruthy();
    const section = screen.getByRole("region", { name: "Mes surlignages" });
    expect(within(section).getByText("à relire")).toBeTruthy();

    fireEvent.click(within(section).getByRole("button", { name: "Modifier la note" }));
    fireEvent.change(within(section).getByLabelText("Note"), { target: { value: "lu" } });
    fireEvent.click(within(section).getByRole("button", { name: "Enregistrer" }));
    expect(await within(section).findByText("lu")).toBeTruthy();
    expect(invokeMock).toHaveBeenCalledWith("set_highlight_note", { id: 4, note: "lu" });

    fireEvent.click(within(section).getByRole("button", { name: "Effacer" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: "Mes surlignages" })).toBeNull());
    expect(screen.queryByText("Le passage clé du billet", { selector: "mark" })).toBeNull();
  });

  it("montre les surlignages déjà faits et dit pourquoi un ajout échoue", async () => {
    invokeMock.mockRejectedValue("impossible de surligner : article disparu, ou trop de surlignages");
    const highlights = [{ id: 1, articleId: 9, quote: "Fin", note: "", createdAt: 0 }];
    render(
      <Reader view={view([el("p", t("Début. Fin."))], { highlights })} sourceName="Blog" onClose={vi.fn()} />,
    );
    expect(screen.getByText("Fin", { selector: "mark" })).toBeTruthy();
    const text = screen.getByText("Fin", { selector: "mark" }).previousSibling!;
    const range = document.createRange();
    range.setStart(text, 0);
    range.setEnd(text, 6);
    window.getSelection()!.removeAllRanges();
    window.getSelection()!.addRange(range);
    fireEvent.click(screen.getByRole("button", { name: "Surligner" }));
    const form = screen.getByRole("form", { name: "Nouveau surlignage" });
    fireEvent.click(within(form).getByRole("button", { name: "Annuler" }));
    expect(screen.queryByRole("form", { name: "Nouveau surlignage" })).toBeNull();
    // La note a pris le focus : on resélectionne le passage.
    window.getSelection()!.removeAllRanges();
    window.getSelection()!.addRange(range);
    fireEvent.click(screen.getByRole("button", { name: "Surligner" }));
    fireEvent.click(
      within(screen.getByRole("form", { name: "Nouveau surlignage" })).getByRole("button", {
        name: "Surligner",
      }),
    );
    expect((await screen.findByRole("alert")).textContent).toContain("trop de surlignages");
  });

  it("propose la fiche de chaque CVE citée", () => {
    const onOpenCve = vi.fn();
    render(
      <Reader
        view={view([], { cves: ["CVE-2021-44228", "CVE-2024-3094"] })}
        sourceName="Blog"
        onClose={vi.fn()}
        onOpenCve={onOpenCve}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "CVE-2024-3094" }));
    expect(onOpenCve).toHaveBeenCalledWith("CVE-2024-3094");
    cleanup();
    render(<Reader view={view([], { cves: [] })} sourceName="Blog" onClose={vi.fn()} onOpenCve={onOpenCve} />);
    expect(screen.queryByText("Failles citées :")).toBeNull();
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

  it("propose l'article entier seulement quand il manque", async () => {
    const full = view([el("p", t("Tout le texte"))], { fullText: "loaded" });
    invokeMock.mockResolvedValue(full);
    const onFullArticle = vi.fn();
    const props = { sourceName: "Exemple", onClose: vi.fn(), onFullArticle };
    const { rerender } = render(<Reader {...props} view={view([], { fullText: "available" })} />);
    fireEvent.click(screen.getByRole("button", { name: "Charger l'article entier" }));
    await waitFor(() => expect(onFullArticle).toHaveBeenCalledWith(full));
    for (const v of [full, view([], { fullText: "unavailable" })]) {
      rerender(<Reader {...props} view={v} />);
      expect(screen.queryByRole("button", { name: "Charger l'article entier" })).toBeNull();
    }
  });

  it("une vidéo propose de la regarder sur YouTube, jamais de la charger en entier", async () => {
    invokeMock.mockResolvedValue(undefined);
    setup(view([el("p", t("Description"))], { video: true, fullText: "unavailable" }));
    expect(screen.getByText("Description")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Ouvrir l'article d'origine" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Charger l'article entier" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Regarder sur YouTube" }));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("open_article", { id: 9 }));
  });

  it("une vidéo sans description le dit ; un article n'a pas le bouton YouTube", () => {
    const empty = view([], { video: true, fullText: "unavailable" });
    empty.article.summary = null;
    setup(empty);
    expect(screen.getByText("Cette vidéo n'a pas de description.")).toBeTruthy();
    cleanup();
    setup(view([el("p", t("Texte"))]));
    expect(screen.queryByRole("button", { name: "Regarder sur YouTube" })).toBeNull();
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
    expect(lien.hasAttribute("href")).toBe(false);
    fireEvent.click(lien);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("open_article_link", { articleId: 9, index: 2 }),
    );
  });

  it("un lien s'ouvre aussi au clavier", async () => {
    invokeMock.mockResolvedValue(undefined);
    setup(view([{ type: "link", index: 0, href: "https://exemple.fr/", children: [t("ici")] }]));
    const lien = screen.getByRole("link", { name: "ici" });
    expect(lien.tabIndex).toBe(0);
    fireEvent.keyDown(lien, { key: "a" });
    expect(invokeMock).not.toHaveBeenCalled();
    fireEvent.keyDown(lien, { key: "Enter" });
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("open_article_link", { articleId: 9, index: 0 }),
    );
  });

  it("les images arrivent de Rust en binaire et s'affichent par une adresse blob:", async () => {
    invokeMock.mockResolvedValue(PNG);
    created.length = 0;
    revoked.length = 0;
    setup(view([{ type: "image", index: 0, alt: "Schéma" }]));
    show(/Image : Schéma/);
    const img = (await screen.findByAltText("Schéma")) as HTMLImageElement;
    expect(img.getAttribute("src")).toBe(BLOB_URL);
    expect(created).toHaveLength(1);
    expect(created[0].type).toBe("image/png");
    expect(created[0].size).toBe(4);
    cleanup();
    expect(revoked).toEqual([BLOB_URL]);
    expect(invokeMock).toHaveBeenCalledWith("load_article_image", {
      articleId: 9,
      index: 0,
      requested: false,
    });
  });

  it.each([
    ["une adresse", "https://evil.fr/pixel.gif"],
    ["un type qui n'est pas une image", packed("text/html", [0x3c])],
    ["du SVG", packed("image/svg+xml", [0x3c])],
    ["une image vide", packed("image/png", [])],
  ])("une réponse qui n'est pas une image reconnue est ignorée : %s", async (_, answer) => {
    invokeMock.mockResolvedValue(answer);
    created.length = 0;
    setup(view([{ type: "image", index: 0, alt: "Pixel" }]));
    show(/Image : Pixel/);
    await screen.findByText("Image indisponible : Pixel");
    expect(screen.queryByAltText("Pixel")).toBeNull();
    expect(created).toHaveLength(0);
  });

  it("seules les images proches de la zone visible sont demandées", async () => {
    invokeMock.mockResolvedValue(PNG);
    setup(
      view([
        { type: "image", index: 0, alt: "Haut" },
        { type: "image", index: 1, alt: "Bas" },
      ]),
    );
    expect(invokeMock).not.toHaveBeenCalled();
    show(/Image : Haut/);
    await screen.findByAltText("Haut");
    expect(invokeMock).toHaveBeenCalledTimes(1);
    expect(screen.queryByAltText("Bas")).toBeNull();
  });

  it("par défaut, aucune image n'est demandée avant le bouton, qui ne vaut que pour l'article", async () => {
    invokeMock.mockResolvedValue(PNG);
    const content = [el("p", { type: "image", index: 0, alt: "Photo" })];
    const first = view(content, { loadImages: false });
    const { rerender } = setup(first);
    expect(screen.getByText("Image non chargée : Photo")).toBeTruthy();
    expect(observed.size).toBe(0);

    fireEvent.click(screen.getByRole("button", { name: "Charger les images" }));
    expect(screen.queryByRole("button", { name: "Charger les images" })).toBeNull();
    show(/Image : Photo/);
    await screen.findByAltText("Photo");
    expect(invokeMock).toHaveBeenCalledWith("load_article_image", {
      articleId: 9,
      index: 0,
      requested: true,
    });

    // Article suivant : ni l'image du précédent, ni sa permission.
    const next = { ...first, article: { ...first.article, id: 10 } };
    rerender(<Reader view={next} sourceName="Exemple" onClose={vi.fn()} />);
    expect(screen.queryByAltText("Photo")).toBeNull();
    expect(screen.getByText("Image non chargée : Photo")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Charger les images" })).toBeTruthy();
    expect(invokeMock).toHaveBeenCalledTimes(1);
  });

  it("sans image, ou si elles se chargent d'office, pas de bouton", () => {
    setup(view([el("p", t("texte"))], { loadImages: false }));
    expect(screen.queryByRole("button", { name: "Charger les images" })).toBeNull();
    cleanup();
    setup(view([{ type: "image", index: 0, alt: "Photo" }]));
    expect(screen.queryByRole("button", { name: "Charger les images" })).toBeNull();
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

  it("ne propose un résumé que si un modèle est prêt", () => {
    setup(view([]));
    expect(screen.queryByRole("button", { name: "Résumer" })).toBeNull();
    cleanup();
    setup(view([], { summarizer: "ollama" }));
    expect(screen.getByRole("button", { name: "Résumer" })).toBeTruthy();
  });

  it("exporte l'article et le dit, sauf si c'est annulé", async () => {
    const answers: (() => unknown)[] = [
      () => false,
      () => true,
      () => {
        throw "disque plein";
      },
    ];
    invokeMock.mockImplementation(async () => answers.shift()!());
    setup(view([el("p", t("texte"))]));
    const button = screen.getByRole("button", { name: "Exporter" });
    await act(async () => fireEvent.click(button));
    expect(invokeMock).toHaveBeenCalledWith("export_article", {
      id: 9,
      utcOffset: -new Date().getTimezoneOffset(),
    });
    expect(screen.queryByRole("status")).toBeNull();
    await act(async () => fireEvent.click(button));
    expect(screen.getByRole("status").textContent).toBe("Article exporté.");
    await act(async () => fireEvent.click(button));
    expect(screen.getByRole("alert").textContent).toBe("disque plein");
    expect(screen.queryByRole("status")).toBeNull();
  });
});
