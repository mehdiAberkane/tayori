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
    });
    expect(screen.queryByText("Premier article")).toBeNull();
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
});
