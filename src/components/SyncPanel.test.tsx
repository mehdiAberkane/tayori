import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { SyncPanel } from "./SyncPanel";
import type { SyncPreview, SyncStatus } from "../services/sync";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
const invokeMock = vi.mocked(invoke);

const off: SyncStatus = {
  folder: null,
  computer: "Mac",
  lastAt: null,
  lastError: null,
  computers: [],
};

const on: SyncStatus = {
  ...off,
  folder: "/Drive/Tayori",
  lastAt: 1_800_000_000,
  computers: [
    { name: "PC du salon", writtenAt: 1_800_000_000, error: null },
    { name: "Vieux PC", writtenAt: null, error: "fichier incomplet" },
  ],
};

const preview: SyncPreview = {
  folder: "/Drive/Tayori",
  computers: ["PC du salon"],
  sourcesReceived: 3,
  categoriesReceived: 1,
  sourcesSent: 2,
};

function routes(answers: Record<string, unknown>) {
  invokeMock.mockImplementation(async (cmd: string) => {
    const answer = answers[cmd];
    if (answer instanceof Error) throw answer.message;
    return answer;
  });
}

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

const click = async (name: string) =>
  fireEvent.click(await screen.findByRole("button", { name }));

describe("SyncPanel", () => {
  it("montre un aperçu et prévient avant d'activer", async () => {
    routes({ sync_status: off, pick_sync_folder: preview, confirm_sync: on });
    const onChanged = vi.fn();
    render(<SyncPanel onChanged={onChanged} />);
    await click("Choisir un dossier partagé…");
    const region = await screen.findByRole("region", {
      name: "Aperçu de la synchronisation",
    });
    expect(region.textContent).toContain("Déjà dans ce dossier : PC du salon");
    expect(region.textContent).toContain("À recevoir : 3 sources, 1 catégorie");
    expect(region.textContent).toContain("À partager : 2 sources");
    expect(region.textContent).toContain("code d'accès");
    expect(invokeMock).not.toHaveBeenCalledWith("confirm_sync");
    fireEvent.click(
      within(region).getByRole("button", {
        name: "Activer la synchronisation",
      }),
    );
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    expect(screen.queryByRole("region")).toBeNull();
    expect(screen.getByText("Dossier : /Drive/Tayori")).toBeTruthy();
  });

  it("annule sans rien activer", async () => {
    routes({ sync_status: off, pick_sync_folder: preview });
    render(<SyncPanel onChanged={vi.fn()} />);
    await click("Choisir un dossier partagé…");
    await click("Annuler");
    expect(screen.queryByRole("region")).toBeNull();
    expect(invokeMock).not.toHaveBeenCalledWith("confirm_sync");
  });

  it("montre les autres ordinateurs et leurs erreurs", async () => {
    routes({ sync_status: { ...on, lastError: "dossier introuvable" } });
    render(<SyncPanel onChanged={vi.fn()} />);
    const list = await screen.findByRole("list", {
      name: "Autres ordinateurs",
    });
    expect(list.textContent).toContain("PC du salon, vu le");
    expect(list.textContent).toContain("Vieux PC : fichier incomplet");
    expect(screen.getByRole("alert").textContent).toBe("dossier introuvable");
  });

  it("synchronise à la demande et s'arrête", async () => {
    routes({
      sync_status: { ...on, computers: [] },
      sync_now: on,
      stop_sync: off,
    });
    const onChanged = vi.fn();
    render(<SyncPanel onChanged={onChanged} />);
    expect(await screen.findByText(/Aucun autre ordinateur/)).toBeTruthy();
    await click("Synchroniser maintenant");
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    await click("Arrêter la synchronisation");
    expect(
      await screen.findByRole("button", {
        name: "Choisir un dossier partagé…",
      }),
    ).toBeTruthy();
  });

  it("dit pourquoi un dossier est refusé", async () => {
    routes({ sync_status: off, pick_sync_folder: new Error("illisible") });
    render(<SyncPanel onChanged={vi.fn()} />);
    await click("Choisir un dossier partagé…");
    expect((await screen.findByRole("alert")).textContent).toContain(
      "illisible",
    );
  });
});
