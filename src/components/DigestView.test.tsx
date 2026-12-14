import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import type { Digest, DigestOverview } from "../services/digest";
import { DigestView } from "./DigestView";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

let advance: (() => void) | null = null;
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (_name: string, handler: () => void) => {
    advance = handler;
    return () => {
      advance = null;
    };
  }),
}));

const digest = (over: Partial<Digest> = {}): Digest => ({
  day: "2026-12-14",
  categoryId: 10,
  category: "IA",
  writtenAt: 0,
  provider: "ollama",
  text: "- Un sujet.",
  articles: 20,
  unread: 57,
  ...over,
});

let state: DigestOverview;

function setup() {
  const onOpenCategory = vi.fn();
  const onOpenSettings = vi.fn();
  render(
    <DigestView
      categories={[{ id: 10, name: "IA", color: null }]}
      onOpenCategory={onOpenCategory}
      onOpenSettings={onOpenSettings}
    />,
  );
  return { onOpenCategory, onOpenSettings };
}

describe("DigestView", () => {
  beforeEach(() => {
    state = { provider: "ollama", topics: 2, running: null, error: null, digests: [] };
    invokeMock.mockImplementation(async (cmd) => (cmd === "get_digests" ? state : undefined));
  });
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
  });

  it("sans modèle, renvoie aux réglages et ne propose rien d'autre", async () => {
    state.provider = null;
    const { onOpenSettings } = setup();
    fireEvent.click(await screen.findByRole("button", { name: "Ouvrir les réglages" }));
    expect(onOpenSettings).toHaveBeenCalled();
    expect(screen.queryByRole("button", { name: "Résumer la journée" })).toBeNull();
  });

  it("dit ce qui sort du PC et ce qui se paie", async () => {
    setup();
    expect(await screen.findByText(/rien ne sort de ce PC/)).toBeTruthy();
    cleanup();
    state.provider = "claude";
    setup();
    expect(await screen.findByText(/partent chez Anthropic.*2 demandes payantes/)).toBeTruthy();
    expect(invokeMock).not.toHaveBeenCalledWith("start_digest");
  });

  it("sans article récent, le bouton est éteint", async () => {
    state.topics = 0;
    setup();
    const button = await screen.findByRole("button", { name: "Résumer la journée" });
    expect((button as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText("Aucun article non lu dans les dernières 24 heures.")).toBeTruthy();
  });

  it("lance, suit l'avancement, puis arrête", async () => {
    setup();
    const start = await screen.findByRole("button", { name: "Résumer la journée" });
    state = { ...state, running: { done: 0, total: 0 } };
    fireEvent.click(start);
    expect(await screen.findByText("Résumé en cours…")).toBeTruthy();
    expect(invokeMock).toHaveBeenCalledWith("start_digest");

    state = { ...state, running: { done: 1, total: 2 }, digests: [digest()] };
    await waitFor(() => expect(advance).not.toBeNull());
    await act(async () => advance?.());
    expect(screen.getByText("Résumé en cours : catégorie 2 sur 2…")).toBeTruthy();
    expect(screen.getByText("- Un sujet.")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Arrêter" }));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("cancel_digest"));
  });

  it("montre pourquoi le dernier essai s'est arrêté, et un refus de départ", async () => {
    state.error = "Ollama ne répond pas";
    setup();
    expect((await screen.findByRole("alert")).textContent).toBe("Ollama ne répond pas");
    invokeMock.mockImplementation(async (cmd) => {
      if (cmd === "start_digest") throw "déjà en cours";
      return state;
    });
    fireEvent.click(screen.getByRole("button", { name: "Résumer la journée" }));
    await waitFor(() => expect(screen.getByRole("alert").textContent).toBe("déjà en cours"));
  });

  it("range les résumés par jour, le plus récent ouvert", async () => {
    state.digests = [
      digest(),
      digest({ categoryId: null, category: null, articles: 1, unread: 1, provider: "claude" }),
      digest({ day: "2026-12-13", category: "Ancien nom" }),
    ];
    const { onOpenCategory } = setup();
    const today = (await screen.findByText("lundi 14 décembre")).closest("details")!;
    const before = screen.getByText("dimanche 13 décembre").closest("details")!;
    expect([today.open, before.open]).toEqual([true, false]);
    expect(today.textContent).toContain("20 articles lus sur 57 non lus, par un modèle local");
    expect(today.textContent).toContain("1 article lu, par Claude");
    // La catégorie a changé de nom : le lien n'est plus sûr.
    expect(before.querySelector("button")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Voir les articles de IA" }));
    expect(onOpenCategory).toHaveBeenCalledWith({ kind: "category", id: 10 });
  });

  it("affiche la réponse du modèle en texte brut", async () => {
    const evil = '<img src="https://pirate.example/x"> [clic](https://pirate.example)';
    state.digests = [digest({ text: evil })];
    setup();
    expect(await screen.findByText(evil)).toBeTruthy();
    expect(document.body.querySelector("img, a, script")).toBeNull();
  });
});
