import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import type { Agenda, Release } from "../services/agenda";
import { AgendaView } from "./AgendaView";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

let updated: (() => void) | null = null;
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (_name: string, handler: () => void) => {
    updated = handler;
    return () => {
      updated = null;
    };
  }),
}));

/** Secondes d'une date locale. */
const at = (day: number, hour: number) => new Date(2026, 11, day, hour).getTime() / 1000;

const release = (over: Partial<Release> = {}): Release => ({
  id: 1,
  seriesId: 10,
  title: "Un titre",
  altTitle: "A title",
  episode: 5,
  episodes: 12,
  airsAt: at(14, 16),
  hasCover: false,
  ...over,
});

let agenda: Agenda;

describe("AgendaView", () => {
  beforeEach(() => {
    agenda = { enabled: true, fetchedAt: 0, error: null, releases: [release()], reminders: [] };
    invokeMock.mockImplementation(async (cmd) => (cmd === "open_series" ? undefined : agenda));
  });
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
  });

  it("coupé, dit ce qui sera demandé et n'active rien tout seul", async () => {
    agenda = { ...agenda, enabled: false, fetchedAt: null, releases: [] };
    render(<AgendaView />);
    const button = await screen.findByRole("button", { name: "Activer l'agenda" });
    expect(screen.getByText(/AniList voit votre adresse IP/)).toBeTruthy();
    expect(invokeMock.mock.calls.map(([cmd]) => cmd)).toEqual(["get_agenda"]);
    agenda = { ...agenda, enabled: true };
    fireEvent.click(button);
    expect(await screen.findByText("Chargement de la semaine…")).toBeTruthy();
    expect(invokeMock).toHaveBeenCalledWith("set_agenda_enabled", { enabled: true });
    agenda = { ...agenda, fetchedAt: 0, releases: [release()] };
    await waitFor(() => expect(updated).not.toBeNull());
    await act(async () => updated?.());
    expect(screen.getByText("Un titre")).toBeTruthy();
  });

  it("filtre la semaine par titre, sans majuscules ni accents", async () => {
    agenda.releases = [
      release({ id: 1, seriesId: 10, title: "Sousou no Frieren", altTitle: "Frieren: Beyond Journey's End" }),
      release({ id: 2, seriesId: 20, title: "Dan Da Dan", altTitle: null }),
      release({ id: 3, seriesId: 30, title: "Pokémon", altTitle: null }),
    ];
    render(<AgendaView />);
    const box = await screen.findByRole("searchbox", { name: "Chercher une série" });
    fireEvent.change(box, { target: { value: "BEYOND" } });
    expect(screen.getByText("Sousou no Frieren")).toBeTruthy();
    expect(screen.queryByText("Dan Da Dan")).toBeNull();
    fireEvent.change(box, { target: { value: "pokemon" } });
    expect(screen.getByText("Pokémon")).toBeTruthy();
    fireEvent.change(box, { target: { value: "inconnue" } });
    expect(screen.getByText(/Aucune sortie de cette semaine ne correspond/)).toBeTruthy();
    fireEvent.change(box, { target: { value: "" } });
    expect(screen.getByText("Dan Da Dan")).toBeTruthy();
    expect(invokeMock).not.toHaveBeenCalledWith("search_series", expect.anything());
  });

  it("cherche sur AniList à la demande et active le rappel d'une série trouvée", async () => {
    const found = [
      {
        seriesId: 99,
        title: "One Piece",
        altTitle: null,
        episodes: null,
        nextAirsAt: at(20, 17),
        nextEpisode: 1150,
        hasCover: false,
      },
      {
        seriesId: 98,
        title: "One Punch Man",
        altTitle: null,
        episodes: 12,
        nextAirsAt: null,
        nextEpisode: null,
        hasCover: false,
      },
    ];
    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === "search_series") return found;
      if (cmd === "set_reminder") {
        const { seriesId } = args as { seriesId: number };
        agenda = { ...agenda, reminders: [{ seriesId, title: "One Piece" }] };
      }
      return agenda;
    });
    render(<AgendaView />);
    const box = await screen.findByRole("searchbox", { name: "Chercher une série" });
    expect(screen.queryByRole("button", { name: "Chercher sur AniList" })).toBeNull();
    fireEvent.change(box, { target: { value: "one" } });
    fireEvent.click(screen.getByRole("button", { name: "Chercher sur AniList" }));
    const results = await screen.findByRole("region", { name: "Résultats AniList" });
    expect(invokeMock).toHaveBeenCalledWith("search_series", { text: "one" });
    expect(results.textContent).toContain("Épisode 1150 le");
    expect(results.textContent).toContain("Pas de prochain épisode annoncé");
    fireEvent.click(screen.getByRole("button", { name: "Me prévenir des sorties de One Piece" }));
    await waitFor(() =>
      expect(
        screen
          .getByRole("button", { name: "Me prévenir des sorties de One Piece" })
          .getAttribute("aria-pressed"),
      ).toBe("true"),
    );
    expect(invokeMock).toHaveBeenCalledWith("set_reminder", { seriesId: 99, remind: true });
    // Vider la recherche efface les résultats.
    fireEvent.change(box, { target: { value: "" } });
    expect(screen.queryByRole("region", { name: "Résultats AniList" })).toBeNull();
  });

  it("dit quand AniList ne trouve rien ou refuse", async () => {
    let answer: () => unknown = () => [];
    invokeMock.mockImplementation(async (cmd) => (cmd === "search_series" ? answer() : agenda));
    render(<AgendaView />);
    const box = await screen.findByRole("searchbox", { name: "Chercher une série" });
    fireEvent.change(box, { target: { value: "zzz" } });
    fireEvent.submit(box.closest("form")!);
    expect(await screen.findByText("Aucune série en cours ou annoncée ne correspond.")).toBeTruthy();
    answer = () => {
      throw "recherche sur AniList impossible : trop de demandes";
    };
    fireEvent.submit(box.closest("form")!);
    expect((await screen.findByRole("alert")).textContent).toContain("trop de demandes");
  });

  it("range les sorties par jour, avec l'heure et l'épisode", async () => {
    agenda.releases = [
      release(),
      release({ id: 2, seriesId: 20, title: "Final", altTitle: null, episode: 12 }),
      release({ id: 3, seriesId: 30, title: "Film", altTitle: null, episode: null, airsAt: at(15, 9) }),
      release({ id: 4, seriesId: 40, title: "Long", altTitle: null, episodes: null, airsAt: at(15, 10) }),
    ];
    render(<AgendaView />);
    const monday = await screen.findByRole("region", { name: "lundi 14 décembre" });
    expect(monday.textContent).toContain("16:00");
    expect(monday.textContent).toContain("Épisode 5 sur 12 · A title");
    expect(monday.textContent).toContain("Épisode 12, le dernier");
    const tuesday = screen.getByRole("region", { name: "mardi 15 décembre" });
    expect(tuesday.textContent).toContain("09:00Film");
    expect(tuesday.querySelectorAll("li")).toHaveLength(2);
  });

  it("demande un rappel, filtre dessus, puis le retire", async () => {
    agenda.releases = [release(), release({ id: 2, seriesId: 20, title: "Autre" })];
    render(<AgendaView />);
    const bell = await screen.findByRole("button", { name: "Me prévenir des sorties de Un titre" });
    expect(bell.getAttribute("aria-pressed")).toBe("false");
    agenda = { ...agenda, reminders: [{ seriesId: 10, title: "Un titre" }] };
    fireEvent.click(bell);
    await waitFor(() => expect(bell.getAttribute("aria-pressed")).toBe("true"));
    expect(invokeMock).toHaveBeenCalledWith("set_reminder", { seriesId: 10, remind: true });
    fireEvent.click(screen.getByRole("checkbox", { name: "Seulement mes rappels" }));
    expect(screen.queryByText("Autre")).toBeNull();
    // Sans rappel, le filtre ne cache plus rien.
    agenda = { ...agenda, reminders: [] };
    fireEvent.click(bell);
    expect(await screen.findByText("Autre")).toBeTruthy();
    expect(invokeMock).toHaveBeenCalledWith("set_reminder", { seriesId: 10, remind: false });
  });

  it("permet de retirer un rappel sans sortie cette semaine", async () => {
    agenda.reminders = [{ seriesId: 99, title: "Terminée" }];
    render(<AgendaView />);
    fireEvent.click(await screen.findByRole("button", { name: "Retirer le rappel de Terminée" }));
    expect(invokeMock).toHaveBeenCalledWith("set_reminder", { seriesId: 99, remind: false });
  });

  it("ouvre une série par son numéro et montre les erreurs", async () => {
    agenda.error = "AniList est momentanément indisponible";
    render(<AgendaView />);
    expect((await screen.findByRole("alert")).textContent).toContain("indisponible");
    expect(screen.getByText("Un titre")).toBeTruthy();
    invokeMock.mockRejectedValueOnce("impossible d'ouvrir le navigateur");
    fireEvent.click(screen.getByText("Un titre"));
    await waitFor(() =>
      expect(screen.getByRole("alert").textContent).toBe("impossible d'ouvrir le navigateur"),
    );
    expect(invokeMock).toHaveBeenCalledWith("open_series", { seriesId: 10 });
  });

  it("montre l'affiche chargée par Tayori, une seule fois par série, sinon un emplacement vide", async () => {
    const png = "data:image/png;base64,iVBORw0KGgo=";
    agenda.releases = [
      release({ id: 1, seriesId: 10, hasCover: true }),
      release({ id: 2, seriesId: 20, title: "Sans affiche" }),
      release({ id: 3, seriesId: 30, title: "Refusée", hasCover: true }),
      release({ id: 4, seriesId: 40, title: "Pas une image", hasCover: true }),
    ];
    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd !== "load_series_cover") return agenda;
      const { seriesId } = args as { seriesId: number };
      if (seriesId === 30) throw "affiche refusée : format non reconnu";
      return seriesId === 40 ? "javascript:alert(1)" : png;
    });
    const { container } = render(<AgendaView />);
    await waitFor(() => expect(container.querySelector("img")?.getAttribute("src")).toBe(png));
    expect(container.querySelectorAll("img")).toHaveLength(1);
    expect(container.querySelector("img")?.getAttribute("alt")).toBe("");
    expect(screen.getAllByTestId("cover")).toHaveLength(4);
    const asked = () =>
      invokeMock.mock.calls.filter(([cmd]) => cmd === "load_series_cover").map(([, a]) => a);
    expect(asked()).toEqual([{ seriesId: 10 }, { seriesId: 30 }, { seriesId: 40 }]);
    expect(screen.queryByRole("alert")).toBeNull();

    // Une mise à jour de l'agenda ne recharge pas l'affiche déjà reçue.
    await waitFor(() => expect(updated).not.toBeNull());
    await act(async () => updated?.());
    expect(container.querySelector("img")?.getAttribute("src")).toBe(png);
    expect(asked().filter((a) => (a as { seriesId: number }).seriesId === 10)).toHaveLength(1);
  });

  it("se coupe", async () => {
    render(<AgendaView />);
    fireEvent.click(await screen.findByRole("button", { name: "Couper l'agenda" }));
    expect(invokeMock).toHaveBeenCalledWith("set_agenda_enabled", { enabled: false });
  });
});
