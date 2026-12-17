import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { Sidebar } from "./Sidebar";
import type { Category } from "../services/categories";
import type { Source } from "../services/sources";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

const src = (id: number, title: string, categoryId: number | null): Source => ({
  id,
  feedUrl: `https://${title.toLowerCase()}.fr/feed`,
  siteUrl: null,
  title,
  categoryId,
  lastFetchedAt: null,
  lastError: null,
  createdAt: 0,
  refreshIntervalMinutes: null,
  consecutiveFailures: 0,
  kind: "feed",
  linkSelector: null,
});

const ia: Category = { id: 10, name: "IA", color: "#3a86ff" };
const secu: Category = { id: 20, name: "Sécurité", color: null };
const sources = [src(1, "Alpha", 10), src(2, "Beta", 10), src(3, "Gamma", 20), src(4, "Delta", null)];
const unread = new Map([
  [1, 3],
  [2, 4],
  [4, 2],
]);

function setup(props: Partial<Parameters<typeof Sidebar>[0]> = {}) {
  const onSelect = vi.fn();
  const onChanged = vi.fn();
  render(
    <Sidebar
      sources={sources}
      categories={[ia, secu]}
      unread={unread}
      total={9}
      selection={{ kind: "all" }}
      onSelect={onSelect}
      onOpenPage={vi.fn()}
      onChanged={onChanged}
      {...props}
    />,
  );
  return { onSelect, onChanged };
}

describe("Sidebar", () => {
  beforeEach(() => {
    localStorage.clear();
    invokeMock.mockResolvedValue(true);
  });
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
  });

  it("range les sources par catégorie, avec les non lus par catégorie", () => {
    setup();
    const groupeIa = screen.getByRole("region", { name: "IA" });
    expect(within(groupeIa).getByText("Alpha")).toBeTruthy();
    expect(within(groupeIa).getByText("Beta")).toBeTruthy();
    expect(within(groupeIa).getByLabelText("7 non lus")).toBeTruthy();
    const sans = screen.getByRole("region", { name: "Sans catégorie" });
    expect(within(sans).getByText("Delta")).toBeTruthy();
    expect(within(sans).getAllByLabelText("2 non lus").length).toBeGreaterThan(0);
    expect(screen.getByLabelText("9 non lus")).toBeTruthy();
  });

  it("un clic sur une catégorie affiche son fil", () => {
    const { onSelect } = setup();
    fireEvent.click(screen.getByRole("button", { name: /^Sécurité/ }));
    expect(onSelect).toHaveBeenCalledWith({ kind: "category", id: 20 });
    fireEvent.click(screen.getByRole("button", { name: /^Sans catégorie/ }));
    expect(onSelect).toHaveBeenCalledWith({ kind: "category", id: null });
  });

  it("une catégorie se replie et le reste après un nouveau rendu", () => {
    setup();
    fireEvent.click(screen.getByRole("button", { name: "Replier IA" }));
    expect(screen.queryByText("Alpha")).toBeNull();
    cleanup();
    setup();
    expect(screen.queryByText("Alpha")).toBeNull();
    expect(screen.getByRole("button", { name: "Déplier IA" }).getAttribute("aria-expanded")).toBe(
      "false",
    );
  });

  it("crée une catégorie avec une couleur", async () => {
    const { onChanged } = setup({ categories: [], sources: [src(1, "Alpha", null)] });
    fireEvent.click(screen.getByRole("button", { name: "+ Nouvelle catégorie" }));
    fireEvent.change(screen.getByLabelText("Nom de la catégorie"), { target: { value: "Anime" } });
    fireEvent.click(screen.getByRole("button", { name: "Créer" }));
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    expect(invokeMock).toHaveBeenCalledWith("create_category", {
      name: "Anime",
      color: "#3a86ff",
    });
  });

  it("renomme une catégorie et change sa couleur", async () => {
    const { onChanged } = setup();
    fireEvent.click(screen.getByRole("button", { name: "Actions de IA" }));
    fireEvent.click(screen.getByRole("button", { name: "Renommer la catégorie IA" }));
    fireEvent.change(screen.getByLabelText("Nouveau nom de la catégorie"), {
      target: { value: "Intelligence artificielle" },
    });
    fireEvent.click(screen.getByRole("button", { name: "OK" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("rename_category", {
        id: 10,
        name: "Intelligence artificielle",
      }),
    );

    fireEvent.click(screen.getByRole("button", { name: "Actions de Sécurité" }));
    fireEvent.click(screen.getByRole("button", { name: "Couleur de Sécurité" }));
    fireEvent.click(screen.getByRole("button", { name: "Couleur #ff006e" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("set_category_color", { id: 20, color: "#ff006e" }),
    );
    expect(onChanged).toHaveBeenCalledTimes(2);
  });

  it("supprimer une catégorie demande confirmation et annonce le sort des sources", async () => {
    const { onChanged } = setup();
    fireEvent.click(screen.getByRole("button", { name: "Actions de IA" }));
    fireEvent.click(screen.getByRole("button", { name: "Supprimer la catégorie IA" }));
    expect(invokeMock).not.toHaveBeenCalled();
    expect(
      screen.getByText("Supprimer « IA » ? Ses sources passent dans « Sans catégorie »."),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Supprimer la catégorie" }));
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    expect(invokeMock).toHaveBeenCalledWith("delete_category", { id: 10 });
  });

  it("range une source par le menu", async () => {
    const { onChanged } = setup();
    fireEvent.click(screen.getByRole("button", { name: "Actions de Delta" }));
    fireEvent.change(screen.getByLabelText("Catégorie de Delta"), { target: { value: "20" } });
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    expect(invokeMock).toHaveBeenCalledWith("set_source_category", {
      sourceId: 4,
      categoryId: 20,
    });
  });

  it("range une source par glisser-déposer", async () => {
    const { onChanged } = setup();
    const data = new Map<string, string>();
    const dataTransfer = {
      setData: (type: string, value: string) => data.set(type, value),
      getData: (type: string) => data.get(type) ?? "",
      get types() {
        return [...data.keys()];
      },
      effectAllowed: "",
      dropEffect: "",
    };
    const delta = screen.getByText("Delta").closest("li")!;
    fireEvent.dragStart(delta, { dataTransfer });
    const groupeIa = screen.getByRole("region", { name: "IA" });
    fireEvent.dragOver(groupeIa, { dataTransfer });
    fireEvent.drop(groupeIa, { dataTransfer });
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    expect(invokeMock).toHaveBeenCalledWith("set_source_category", {
      sourceId: 4,
      categoryId: 10,
    });
  });

  it("affiche l'erreur d'un nom déjà pris", async () => {
    invokeMock.mockRejectedValue("une catégorie porte déjà ce nom");
    setup();
    fireEvent.click(screen.getByRole("button", { name: "+ Nouvelle catégorie" }));
    fireEvent.change(screen.getByLabelText("Nom de la catégorie"), { target: { value: "ia" } });
    fireEvent.click(screen.getByRole("button", { name: "Créer" }));
    expect((await screen.findByRole("alert")).textContent).toBe("une catégorie porte déjà ce nom");
  });

  it("propose la vue « à lire plus tard » avec son nombre", () => {
    const { onSelect } = setup({ kept: 3 });
    expect(screen.getByLabelText("3 gardés")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /À lire plus tard/ }));
    expect(onSelect).toHaveBeenCalledWith({ kind: "kept" });
  });

  it("compte les sources à corriger à côté de « Santé des sources »", () => {
    const onOpenPage = vi.fn();
    setup({
      onOpenPage,
      sources: [
        { ...src(1, "Alpha", 10), consecutiveFailures: 3 },
        { ...src(2, "Beta", 10), movedTo: "https://ailleurs.fr/" },
        { ...src(3, "Gamma", 20), consecutiveFailures: 2 },
      ],
    });
    expect(screen.getByLabelText("2 à corriger")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Santé des sources/ }));
    expect(onOpenPage).toHaveBeenCalledWith("health");
  });
});
