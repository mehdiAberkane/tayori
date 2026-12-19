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
import { TransferPanel } from "./TransferPanel";
import type { ImportPreview, RestorePreview } from "../services/transfer";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

const opml: ImportPreview = {
  items: [
    {
      feedUrl: "https://a.example.com/feed",
      title: "Blog A",
      category: "IA",
      status: "new",
    },
    {
      feedUrl: "https://b.example.com/feed",
      title: "Blog B",
      category: null,
      status: "existing",
    },
    {
      feedUrl: "javascript:alert(1)",
      title: "<img src=x onerror=alert(1)>",
      category: null,
      status: "invalid",
      reason: "adresse refusée",
    },
  ],
  newSources: 1,
  existing: 1,
  invalid: 1,
  newCategories: ["IA"],
};

const backup: RestorePreview = {
  exportedAt: 1_800_000_000,
  newSources: 2,
  existingSources: 1,
  invalidSources: 0,
  newCategories: 1,
  readArticles: 10,
  keptArticles: 3,
  articlesLeftOut: 0,
};

function routes(overrides: Record<string, unknown> = {}) {
  invokeMock.mockImplementation(async (cmd: string) => {
    if (cmd in overrides) {
      const v = overrides[cmd];
      if (v instanceof Error) throw v;
      return v;
    }
    switch (cmd) {
      case "pick_opml":
        return opml;
      case "confirm_opml_import":
        return { added: 1, categoriesCreated: 1 };
      case "pick_backup":
        return backup;
      case "confirm_restore":
        return { sourcesAdded: 2, categoriesCreated: 1, articlesRestored: 13 };
      case "cancel_pending":
        return null;
      case "export_opml":
        return true;
      case "export_backup":
        return 0;
    }
    throw new Error(cmd);
  });
}

describe("TransferPanel", () => {
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
  });

  it("montre l'aperçu de l'OPML puis importe après confirmation", async () => {
    routes();
    const onChanged = vi.fn();
    render(<TransferPanel onChanged={onChanged} />);
    fireEvent.click(screen.getByRole("button", { name: "Importer un OPML…" }));
    const region = await screen.findByRole("region", {
      name: "Aperçu de l'import",
    });
    expect(
      within(region).getByText(/1 nouvelle source, 1 déjà suivie, 1 refusée/),
    ).toBeTruthy();
    expect(within(region).getByText("Catégories créées : IA")).toBeTruthy();
    // Le titre venu du fichier est du texte, jamais du HTML.
    expect(
      within(region).getByText(/<img src=x onerror=alert\(1\)>/),
    ).toBeTruthy();
    expect(region.querySelector("img")).toBeNull();
    expect(invokeMock).not.toHaveBeenCalledWith("confirm_opml_import");

    fireEvent.click(
      within(region).getByRole("button", { name: "Importer 1 source" }),
    );
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    expect(invokeMock).toHaveBeenCalledWith("confirm_opml_import");
    expect(screen.getByRole("status").textContent).toBe(
      "1 source ajoutée, 1 catégorie créée.",
    );
    expect(screen.queryByRole("region")).toBeNull();
  });

  it("annuler l'aperçu n'importe rien", async () => {
    routes();
    const onChanged = vi.fn();
    render(<TransferPanel onChanged={onChanged} />);
    fireEvent.click(screen.getByRole("button", { name: "Importer un OPML…" }));
    const region = await screen.findByRole("region", {
      name: "Aperçu de l'import",
    });
    fireEvent.click(within(region).getByRole("button", { name: "Annuler" }));
    expect(screen.queryByRole("region")).toBeNull();
    expect(invokeMock).toHaveBeenCalledWith("cancel_pending");
    expect(invokeMock).not.toHaveBeenCalledWith("confirm_opml_import");
    expect(onChanged).not.toHaveBeenCalled();
  });

  it("ne fait rien quand la fenêtre de choix est annulée", async () => {
    routes({ pick_opml: null });
    render(<TransferPanel onChanged={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "Importer un OPML…" }));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("pick_opml"));
    expect(screen.queryByRole("region")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("affiche l'erreur d'un fichier refusé", async () => {
    routes({ pick_opml: new Error("fichier trop gros") });
    render(<TransferPanel onChanged={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "Importer un OPML…" }));
    expect((await screen.findByRole("alert")).textContent).toContain(
      "fichier trop gros",
    );
  });

  it("désactive l'import quand rien n'est nouveau", async () => {
    routes({ pick_opml: { ...opml, newSources: 0, items: [opml.items[1]] } });
    render(<TransferPanel onChanged={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "Importer un OPML…" }));
    const region = await screen.findByRole("region", {
      name: "Aperçu de l'import",
    });
    expect(
      (
        within(region).getByRole("button", {
          name: "Importer 0 source",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
  });

  it("restaure une sauvegarde après aperçu", async () => {
    routes();
    const onChanged = vi.fn();
    render(<TransferPanel onChanged={onChanged} />);
    fireEvent.click(
      screen.getByRole("button", { name: "Restaurer une sauvegarde…" }),
    );
    const region = await screen.findByRole("region", {
      name: "Aperçu de la restauration",
    });
    expect(
      within(region).getByText(/2 nouvelles sources, 1 déjà suivie/),
    ).toBeTruthy();
    expect(
      within(region).getByText(/10 articles lus, 3 articles gardés/),
    ).toBeTruthy();
    expect(within(region).queryByText(/laissés? de côté/)).toBeNull();
    fireEvent.click(within(region).getByRole("button", { name: "Restaurer" }));
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    expect(screen.getByRole("status").textContent).toBe(
      "Sauvegarde restaurée : 2 sources ajoutées, 13 articles restaurés.",
    );
  });

  it("annonce les articles laissés de côté par la borne par source", async () => {
    routes({ pick_backup: { ...backup, articlesLeftOut: 15 } });
    render(<TransferPanel onChanged={vi.fn()} />);
    fireEvent.click(
      screen.getByRole("button", { name: "Restaurer une sauvegarde…" }),
    );
    const region = await screen.findByRole("region", {
      name: "Aperçu de la restauration",
    });
    expect(region.textContent).toContain(
      "15 articles laissés de côté : 2 000 au plus par source, les gardés d’abord.",
    );
  });

  it("exporte et sauvegarde, sans message si annulé", async () => {
    routes({ export_backup: null });
    render(<TransferPanel onChanged={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "Exporter en OPML…" }));
    await waitFor(() =>
      expect(screen.getByRole("status").textContent).toBe(
        "Sources exportées en OPML.",
      ),
    );
    fireEvent.click(screen.getByRole("button", { name: "Sauvegarder…" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("export_backup"),
    );
    await waitFor(() =>
      expect(screen.getByRole("status").textContent).toBe(""),
    );
  });

  it.each([
    [0, "Sauvegarde enregistrée."],
    [
      2,
      "Sauvegarde enregistrée, mais trop grosse pour tout contenir : 2 articles gardés y sont sans leur contenu.",
    ],
  ])("dit si des contenus manquent à la sauvegarde (%i)", async (n, text) => {
    routes({ export_backup: n });
    render(<TransferPanel onChanged={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "Sauvegarder…" }));
    await waitFor(() =>
      expect(screen.getByRole("status").textContent).toBe(text),
    );
  });
});
