import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { SourceList } from "./SourceList";
import type { Source } from "../services/sources";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

const source: Source = {
  id: 3,
  feedUrl: "https://exemple.fr/feed",
  siteUrl: null,
  title: "Exemple",
  categoryId: null,
  lastFetchedAt: null,
  lastError: null,
  createdAt: 0,
  refreshIntervalMinutes: null,
  consecutiveFailures: 0,
  kind: "feed",
  linkSelector: null,
};

function openActions(name: string) {
  fireEvent.click(screen.getByRole("button", { name: `Actions de ${name}` }));
}

describe("SourceList", () => {
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
  });

  it("affiche un état vide", () => {
    render(<SourceList sources={[]} onChanged={vi.fn()} />);
    expect(screen.getByText("Aucune source pour l'instant.")).toBeTruthy();
  });

  it("signale une page suivie", () => {
    render(
      <SourceList
        sources={[{ ...source, kind: "page", linkSelector: "h2 a" }]}
        onChanged={vi.fn()}
      />,
    );
    expect(screen.getByText(/Page suivie ·/)).toBeTruthy();
  });

  it("signale une source en HTTP, non chiffrée", () => {
    render(
      <SourceList
        sources={[source, { ...source, id: 2, title: "Ancien", feedUrl: "http://ancien.fr/rss" }]}
        onChanged={vi.fn()}
      />,
    );
    const marks = screen.getAllByText(/HTTP ·/);
    expect(marks).toHaveLength(1);
    expect(marks[0].getAttribute("title")).toMatch(/Non chiffré/);
  });

  it("affiche le nom et le site de chaque source", () => {
    render(<SourceList sources={[source]} onChanged={vi.fn()} />);
    expect(screen.getByText("Exemple")).toBeTruthy();
    expect(screen.getByText("exemple.fr")).toBeTruthy();
  });

  it("ne montre les actions d'une source qu'à la demande", () => {
    const sources = [source, { ...source, id: 4, title: "Autre" }];
    render(<SourceList sources={sources} categories={[]} onChanged={vi.fn()} />);
    // Fermées, elles ne sont pas dans la page : transparentes, elles cachaient le nom.
    expect(screen.queryByRole("button", { name: "Renommer Exemple" })).toBeNull();
    expect(screen.queryByLabelText("Catégorie de Exemple")).toBeNull();
    expect(screen.getByText("Exemple").getAttribute("title")).toBe("Exemple");

    openActions("Exemple");
    expect(screen.getByLabelText("Catégorie de Exemple")).toBeTruthy();
    openActions("Autre");
    expect(screen.queryByRole("button", { name: "Renommer Exemple" })).toBeNull();

    // Échap referme et rend le clavier au bouton.
    fireEvent.keyDown(screen.getByRole("button", { name: "Renommer Autre" }), { key: "Escape" });
    expect(screen.queryByRole("button", { name: "Renommer Autre" })).toBeNull();
    const more = screen.getByRole("button", { name: "Actions de Autre" });
    expect(document.activeElement).toBe(more);
    expect(more.getAttribute("aria-expanded")).toBe("false");
  });

  it("renomme une source", async () => {
    const onChanged = vi.fn();
    invokeMock.mockResolvedValue({ ...source, title: "Nouveau" });
    render(<SourceList sources={[source]} onChanged={onChanged} />);

    openActions("Exemple");
    fireEvent.click(screen.getByRole("button", { name: "Renommer Exemple" }));
    fireEvent.change(screen.getByLabelText("Nouveau nom"), { target: { value: "Nouveau" } });
    fireEvent.click(screen.getByRole("button", { name: "OK" }));

    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    expect(invokeMock).toHaveBeenCalledWith("rename_source", { id: 3, title: "Nouveau" });
  });

  it("règle le chargement des articles entiers, sauf pour une base de vulnérabilités", async () => {
    invokeMock.mockResolvedValue(true);
    const onChanged = vi.fn();
    const { rerender } = render(<SourceList sources={[source]} onChanged={onChanged} />);
    fireEvent.click(screen.getByRole("button", { name: "Actions de Exemple" }));
    const name = "Articles entiers de Exemple";
    fireEvent.click(screen.getByRole("button", { name }));
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    expect(invokeMock).toHaveBeenCalledWith("set_source_load_full", { id: source.id, load: true });
    rerender(<SourceList sources={[{ ...source, loadFull: true }]} onChanged={onChanged} />);
    expect(screen.getByRole("button", { name }).getAttribute("aria-pressed")).toBe("true");
    rerender(<SourceList sources={[{ ...source, kind: "vuln" }]} onChanged={onChanged} />);
    expect(screen.queryByRole("button", { name })).toBeNull();
  });

  it("ne supprime qu'après confirmation", async () => {
    const onChanged = vi.fn();
    invokeMock.mockResolvedValue(true);
    render(<SourceList sources={[source]} onChanged={onChanged} />);

    openActions("Exemple");
    fireEvent.click(screen.getByRole("button", { name: "Supprimer Exemple" }));
    expect(invokeMock).not.toHaveBeenCalled();
    expect(screen.getByText("Supprimer « Exemple » et tous ses articles ?")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Confirmer la suppression" }));

    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    expect(invokeMock).toHaveBeenCalledWith("delete_source", { id: 3 });
  });

  it("annuler la suppression ne supprime rien", () => {
    render(<SourceList sources={[source]} onChanged={vi.fn()} />);

    openActions("Exemple");
    fireEvent.click(screen.getByRole("button", { name: "Supprimer Exemple" }));
    fireEvent.click(screen.getByRole("button", { name: "Annuler" }));

    expect(invokeMock).not.toHaveBeenCalled();
    expect(screen.getByText("Exemple")).toBeTruthy();
  });

  it("affiche l'erreur d'un renommage refusé", async () => {
    invokeMock.mockRejectedValue("le nom de la source ne peut pas être vide");
    render(<SourceList sources={[source]} onChanged={vi.fn()} />);

    openActions("Exemple");
    fireEvent.click(screen.getByRole("button", { name: "Renommer Exemple" }));
    fireEvent.change(screen.getByLabelText("Nouveau nom"), { target: { value: " " } });
    fireEvent.click(screen.getByRole("button", { name: "OK" }));

    expect((await screen.findByRole("alert")).textContent).toBe(
      "le nom de la source ne peut pas être vide",
    );
  });

  it("actualise une seule source", async () => {
    const onChanged = vi.fn();
    invokeMock.mockResolvedValue({ sourceId: 3, status: "updated", newArticles: 2 });
    render(<SourceList sources={[source]} onChanged={onChanged} />);

    openActions("Exemple");
    fireEvent.click(screen.getByRole("button", { name: "Actualiser Exemple" }));

    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    expect(invokeMock).toHaveBeenCalledWith("refresh_source", { id: 3 });
  });

  it("affiche la dernière erreur d'une source, en texte", () => {
    const broken = { ...source, lastError: "<b>réponse HTTP 500</b>", lastFetchedAt: 1 };
    render(<SourceList sources={[broken]} onChanged={vi.fn()} />);
    const line = screen.getByText("Erreur : <b>réponse HTTP 500</b>");
    expect(line.querySelector("b")).toBeNull();
  });

  it("affiche la date du dernier passage réussi", () => {
    render(<SourceList sources={[{ ...source, lastFetchedAt: 1_765_000_000 }]} onChanged={vi.fn()} />);
    expect(screen.getByText(/^Actualisé /)).toBeTruthy();
  });

  it("signale une source après plusieurs échecs d'affilée", () => {
    render(
      <SourceList
        sources={[{ ...source, lastError: "délai dépassé", consecutiveFailures: 4 }]}
        onChanged={vi.fn()}
      />,
    );
    expect(screen.getByText("⚠ En échec (4 tentatives) : délai dépassé")).toBeTruthy();
  });
});
