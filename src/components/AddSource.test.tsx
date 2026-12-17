import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { AddSource } from "./AddSource";
import type { FeedPreview } from "../services/sources";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

const blog: FeedPreview = {
  feedUrl: "https://exemple.fr/feed",
  title: "Blog d'exemple",
  siteUrl: "https://exemple.fr/",
  items: [
    { title: "Premier article", publishedAt: 1_765_000_000 },
    { title: "", publishedAt: null },
  ],
};

function search(address: string) {
  fireEvent.change(screen.getByLabelText("Adresse d'un site ou d'un flux"), {
    target: { value: address },
  });
  fireEvent.click(screen.getByRole("button", { name: "Chercher" }));
}

describe("AddSource", () => {
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
  });

  it("montre l'aperçu du flux trouvé puis l'ajoute", async () => {
    const onAdded = vi.fn();
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "discover_feeds") return [blog];
      if (cmd === "add_source") return { id: 7, title: blog.title };
      throw new Error(cmd);
    });
    render(<AddSource onAdded={onAdded} />);

    search("exemple.fr");

    expect(await screen.findByText("Blog d'exemple")).toBeTruthy();
    expect(screen.getByText("Premier article")).toBeTruthy();
    expect(screen.getByText("(sans titre)")).toBeTruthy();
    expect(screen.getByText("Site : exemple.fr")).toBeTruthy();
    expect(invokeMock).toHaveBeenCalledWith("discover_feeds", { url: "exemple.fr" });

    fireEvent.click(screen.getByRole("button", { name: "Ajouter Blog d'exemple" }));

    await waitFor(() => expect(onAdded).toHaveBeenCalledWith({ id: 7, title: blog.title }));
    expect(invokeMock).toHaveBeenCalledWith("add_source", {
      feedUrl: blog.feedUrl,
      title: blog.title,
      siteUrl: blog.siteUrl,
      categoryId: null,
      linkSelector: null,
    });
    expect(screen.queryByText("Premier article")).toBeNull();
  });

  it("prévient quand le flux trouvé n'est qu'en HTTP", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "discover_feeds")
        return [blog, { ...blog, title: "Ancien", feedUrl: "http://exemple.fr/rss" }];
      throw new Error(cmd);
    });
    render(<AddSource onAdded={vi.fn()} />);
    search("http://exemple.fr");
    expect(await screen.findByText("Ancien")).toBeTruthy();
    expect(screen.getAllByText(/Non chiffré \(HTTP\)/)).toHaveLength(1);
  });

  it("laisse choisir quand le site propose plusieurs flux", async () => {
    invokeMock.mockResolvedValue([
      blog,
      { ...blog, feedUrl: "https://exemple.fr/atom.xml", title: "Commentaires" },
    ]);
    render(<AddSource onAdded={vi.fn()} />);

    search("exemple.fr");

    expect(await screen.findByText(/propose 2 flux/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Ajouter Commentaires" })).toBeTruthy();
  });

  it("affiche l'erreur renvoyée par Rust", async () => {
    invokeMock.mockRejectedValue("adresse interne refusée (localhost)");
    render(<AddSource onAdded={vi.fn()} />);

    search("localhost");

    expect((await screen.findByRole("alert")).textContent).toBe(
      "adresse interne refusée (localhost)",
    );
  });

  it("affiche le HTML d'un flux comme du texte", async () => {
    const piege = '<img src=x onerror="alert(1)">Titre';
    invokeMock.mockResolvedValue([
      { ...blog, title: piege, items: [{ title: "<script>alert(1)</script>", publishedAt: null }] },
    ]);
    const { container } = render(<AddSource onAdded={vi.fn()} />);

    search("exemple.fr");

    expect(await screen.findByText(piege)).toBeTruthy();
    expect(screen.getByText("<script>alert(1)</script>")).toBeTruthy();
    expect(container.querySelector("img")).toBeNull();
    expect(container.querySelector("script")).toBeNull();
  });

  it("ne cherche pas une adresse vide", () => {
    render(<AddSource onAdded={vi.fn()} />);
    expect(
      (screen.getByRole("button", { name: "Chercher" }) as HTMLButtonElement).disabled,
    ).toBe(true);
  });

  it("range la source dans la catégorie choisie à l'ajout", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "discover_feeds") return [blog];
      if (cmd === "add_source") return { id: 7, title: blog.title };
      throw new Error(cmd);
    });
    render(<AddSource onAdded={vi.fn()} categories={[{ id: 4, name: "IA", color: null }]} />);
    fireEvent.change(screen.getByLabelText("Catégorie"), { target: { value: "4" } });
    search("exemple.fr");
    fireEvent.click(await screen.findByRole("button", { name: "Ajouter Blog d'exemple" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("add_source", expect.objectContaining({ categoryId: 4 })),
    );
  });

  it("dit quels comptes et dépôts s'ajoutent par leur adresse", () => {
    render(<AddSource onAdded={vi.fn()} />);
    for (const name of ["YouTube", "Mastodon", "Bluesky", "GitLab, Codeberg, Forgejo ou Gitea"]) {
      expect(screen.getByText(new RegExp(name))).toBeTruthy();
    }
  });

  describe("page web suivie", () => {
    const page = {
      pageUrl: "https://exemple.fr/actus",
      title: "Actus d'exemple",
      links: [
        { url: "https://exemple.fr/actus/1", title: "Premier lien" },
        { url: "https://exemple.fr/actus/2", title: '<img src=x onerror="alert(1)">' },
      ],
      total: 14,
    };

    function previewPageWith(address: string, selector: string) {
      fireEvent.click(screen.getByRole("button", { name: "Page web suivie" }));
      fireEvent.change(screen.getByLabelText("Adresse de la page"), {
        target: { value: address },
      });
      fireEvent.change(screen.getByLabelText("Sélecteur CSS des liens d'articles"), {
        target: { value: selector },
      });
      fireEvent.click(screen.getByRole("button", { name: "Aperçu" }));
    }

    it("montre les liens trouvés puis suit la page avec son sélecteur", async () => {
      const onAdded = vi.fn();
      invokeMock.mockImplementation(async (cmd: string) => {
        if (cmd === "preview_page") return page;
        if (cmd === "add_source") return { id: 9, title: page.title, kind: "page" };
        throw new Error(cmd);
      });
      const { container } = render(<AddSource onAdded={onAdded} />);

      previewPageWith("exemple.fr/actus", "  article h2 a ");

      expect(await screen.findByText("Actus d'exemple")).toBeTruthy();
      expect(invokeMock).toHaveBeenCalledWith("preview_page", {
        url: "exemple.fr/actus",
        selector: "article h2 a",
      });
      expect(screen.getByText("Premier lien")).toBeTruthy();
      expect(screen.getByText("14 liens trouvés (les 2 premiers ci-dessous)")).toBeTruthy();
      // Le texte d'une page est affiché tel quel, jamais comme du HTML ; les
      // liens ne sont pas cliquables.
      expect(screen.getByText('<img src=x onerror="alert(1)">')).toBeTruthy();
      expect(container.querySelector("img")).toBeNull();
      expect(container.querySelector("a")).toBeNull();

      fireEvent.click(screen.getByRole("button", { name: "Suivre Actus d'exemple" }));

      await waitFor(() => expect(onAdded).toHaveBeenCalled());
      expect(invokeMock).toHaveBeenCalledWith("add_source", {
        feedUrl: page.pageUrl,
        title: page.title,
        siteUrl: page.pageUrl,
        categoryId: null,
        linkSelector: "article h2 a",
      });
      expect(screen.queryByText("Premier lien")).toBeNull();
    });

    it("affiche l'erreur d'un sélecteur qui ne trouve rien", async () => {
      invokeMock.mockRejectedValue(
        "aucun lien d'article trouvé sur la page avec le sélecteur « .x a »",
      );
      render(<AddSource onAdded={vi.fn()} />);

      previewPageWith("https://exemple.fr/", ".x a");

      expect((await screen.findByRole("alert")).textContent).toContain("« .x a »");
    });

    it("demande une adresse et un sélecteur avant l'aperçu", () => {
      render(<AddSource onAdded={vi.fn()} />);
      fireEvent.click(screen.getByRole("button", { name: "Page web suivie" }));
      const apercu = screen.getByRole("button", { name: "Aperçu" }) as HTMLButtonElement;
      expect(apercu.disabled).toBe(true);
      fireEvent.change(screen.getByLabelText("Adresse de la page"), {
        target: { value: "exemple.fr" },
      });
      expect(apercu.disabled).toBe(true);
      fireEvent.change(screen.getByLabelText("Sélecteur CSS des liens d'articles"), {
        target: { value: "a" },
      });
      expect(apercu.disabled).toBe(false);
    });

    it("changer de type efface l'aperçu précédent", async () => {
      invokeMock.mockResolvedValue([blog]);
      render(<AddSource onAdded={vi.fn()} />);
      search("exemple.fr");
      expect(await screen.findByText("Blog d'exemple")).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: "Page web suivie" }));
      expect(screen.queryByText("Blog d'exemple")).toBeNull();
      expect(
        screen.getByRole("button", { name: "Page web suivie" }).getAttribute("aria-pressed"),
      ).toBe("true");
    });
  });

  describe("vulnérabilités", () => {
    function open() {
      const onAdded = vi.fn();
      invokeMock.mockResolvedValue({ id: 9, title: "Base" });
      render(<AddSource onAdded={onAdded} />);
      fireEvent.click(screen.getByRole("button", { name: "Vulnérabilités" }));
      return onAdded;
    }
    const choose = (kind: string) =>
      fireEvent.change(screen.getByLabelText("Base à suivre"), { target: { value: kind } });
    const follow = () => screen.getByRole("button", { name: "Suivre" }) as HTMLButtonElement;

    it.each(["kev", "certfrAvis", "certfrAlertes"])("suit %s en un clic", async (kind) => {
      const onAdded = open();
      choose(kind);
      fireEvent.click(follow());
      await waitFor(() => expect(onAdded).toHaveBeenCalled());
      expect(invokeMock).toHaveBeenCalledWith("add_vuln_source", {
        provider: { kind },
        categoryId: null,
      });
    });

    it("demande le langage pour GitHub", async () => {
      const onAdded = open();
      choose("github");
      fireEvent.change(screen.getByLabelText("Langage ou gestionnaire de paquets"), {
        target: { value: "rust" },
      });
      fireEvent.click(follow());
      await waitFor(() => expect(onAdded).toHaveBeenCalled());
      expect(invokeMock).toHaveBeenCalledWith("add_vuln_source", {
        provider: { kind: "github", ecosystem: "rust" },
        categoryId: null,
      });
    });

    it("exige un mot-clé pour la NVD et montre un refus", async () => {
      const onAdded = open();
      choose("nvd");
      expect(follow().disabled).toBe(true);
      fireEvent.change(screen.getByLabelText("Mot-clé"), { target: { value: "é" } });
      invokeMock.mockRejectedValue("mot-clé refusé");
      fireEvent.click(follow());
      expect(await screen.findByText(/mot-clé refusé/)).toBeTruthy();
      expect(onAdded).not.toHaveBeenCalled();
    });
  });
});
