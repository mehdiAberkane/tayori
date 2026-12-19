import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { HealthView } from "./HealthView";
import { describeInterval, describePace, silentSince, type SourceHealth } from "../services/health";
import type { Source } from "../services/sources";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

const DAY = 86_400;
const NOW = Math.floor(Date.now() / 1000);

const src = (id: number, title: string, over: Partial<Source> = {}): Source => ({
  id,
  feedUrl: `https://s${id}.fr/feed`,
  siteUrl: null,
  title,
  categoryId: null,
  lastFetchedAt: NOW,
  lastError: null,
  createdAt: NOW - 400 * DAY,
  refreshIntervalMinutes: null,
  consecutiveFailures: 0,
  kind: "feed",
  linkSelector: null,
  movedTo: null,
  ...over,
});

const state = (sourceId: number, over: Partial<SourceHealth> = {}): SourceHealth => ({
  sourceId,
  lastArticleAt: NOW - DAY,
  perWeek: 14,
  intervalMinutes: 30,
  suggestedMinutes: null,
  reading: null,
  ...over,
});

function setup(
  sources: Source[],
  health: SourceHealth[],
  answers: Record<string, (args: unknown) => unknown> = {},
) {
  invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
    if (cmd === "sources_health") return health;
    if (cmd in answers) return answers[cmd](args);
    throw new Error(`commande inattendue : ${cmd}`);
  });
  const props = { onOpenSource: vi.fn(), onChanged: vi.fn() };
  render(<HealthView sources={sources} {...props} />);
  return props;
}

const group = (name: string) => within(screen.getByRole("region", { name }));

describe("HealthView", () => {
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
  });

  it("signale une source jamais lue et dit ce qui a été lu des autres", async () => {
    setup(
      [src(1, "Ignorée"), src(2, "Lue"), src(3, "Discrète")],
      [
        state(1, { reading: { received: 40, read: 0 } }),
        state(2, { reading: { received: 40, read: 3 } }),
        state(3, { reading: { received: 2, read: 0 } }),
      ],
    );
    await screen.findByRole("region", { name: "À améliorer" });
    const improve = group("À améliorer");
    expect(improve.getByText(/Jamais lue : aucun de ses 40 articles/)).toBeTruthy();
    expect(improve.getByRole("button", { name: "Supprimer Ignorée" })).toBeTruthy();
    const fine = group("En bonne santé");
    expect(fine.getByText(/3 lus sur 40/)).toBeTruthy();
    // Trop peu d'articles pour en juger.
    expect(fine.getByText(/0 lu sur 2/)).toBeTruthy();
    expect(screen.queryAllByText(/Jamais lue/)).toHaveLength(1);
  });

  it("range les sources selon ce qu'elles demandent", async () => {
    const { onOpenSource } = setup(
      [
        src(1, "Muette"),
        src(2, "En panne", { lastError: "erreur HTTP 404", consecutiveFailures: 12 }),
        src(3, "Déplacée", { movedTo: "https://ailleurs.fr/rss" }),
        src(4, "En clair", { feedUrl: "http://s4.fr/feed" }),
        src(5, "Trop lue"),
        src(6, "Parfaite"),
      ],
      [
        state(1, { lastArticleAt: NOW - 120 * DAY, perWeek: 0 }),
        state(2),
        state(3),
        state(4),
        state(5, { suggestedMinutes: 1440 }),
        state(6),
      ],
    );
    await screen.findByRole("region", { name: "À corriger" });
    const names = (label: string) =>
      group(label)
        .getAllByRole("listitem")
        .map((li) => li.querySelector("button")!.textContent);
    expect(names("À corriger")).toEqual(["Muette", "En panne", "Déplacée"]);
    expect(names("À améliorer")).toEqual(["En clair", "Trop lue"]);
    expect(names("En bonne santé")).toEqual(["Parfaite"]);
    expect(screen.getByText(/En panne depuis 12 passages : erreur HTTP 404/)).toBeTruthy();
    expect(screen.getByText("https://ailleurs.fr/rss")).toBeTruthy();
    expect(screen.getByText(/Non chiffré/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Parfaite" }));
    expect(onOpenSource).toHaveBeenCalledWith(6);

    // Le seuil est réglable : à 6 mois, la première n'est plus muette.
    fireEvent.change(screen.getByLabelText("Muette après"), { target: { value: "180" } });
    expect(names("À corriger")).toEqual(["En panne", "Déplacée"]);
  });

  it("adopte la nouvelle adresse puis la vérifie", async () => {
    const { onChanged } = setup([src(3, "Blog", { movedTo: "https://b.fr/" })], [state(3)], {
      adopt_source_address: () => src(3, "Blog"),
      refresh_source: () => ({ sourceId: 3, status: "notModified" }),
    });
    fireEvent.click(
      await screen.findByRole("button", { name: "Adopter la nouvelle adresse de Blog" }),
    );
    await waitFor(() =>
      expect(screen.getByRole("status").textContent).toBe(
        "« Blog » est suivie à sa nouvelle adresse.",
      ),
    );
    expect(invokeMock).toHaveBeenCalledWith("adopt_source_address", { id: 3 });
    expect(invokeMock).toHaveBeenCalledWith("refresh_source", { id: 3 });
    expect(onChanged).toHaveBeenCalled();
  });

  it("dit pourquoi une adresse n'est pas adoptée ou une source ne répond pas", async () => {
    setup(
      [src(3, "Blog", { movedTo: "https://b.fr/", lastError: "délai", consecutiveFailures: 1 })],
      [state(3)],
      {
        adopt_source_address: () => {
          throw "une autre source suit déjà cette adresse";
        },
        refresh_source: () => ({ sourceId: 3, status: "failed", error: "toujours en panne" }),
      },
    );
    fireEvent.click(await screen.findByRole("button", { name: /Adopter/ }));
    expect((await screen.findByRole("alert")).textContent).toContain("une autre source");
    fireEvent.click(screen.getByRole("button", { name: "Réessayer Blog" }));
    await waitFor(() =>
      expect(screen.getByRole("alert").textContent).toBe("toujours en panne"),
    );
  });

  it("applique l'intervalle conseillé", async () => {
    setup([src(5, "Lente")], [state(5, { perWeek: 1, suggestedMinutes: 1440 })], {
      set_source_interval: () => true,
    });
    fireEvent.click(await screen.findByRole("button", { name: /Appliquer l'intervalle/ }));
    await waitFor(() =>
      expect(screen.getByRole("status").textContent).toBe(
        "« Lente » : lue maintenant une fois par jour.",
      ),
    );
    expect(invokeMock).toHaveBeenCalledWith("set_source_interval", { sourceId: 5, minutes: 1440 });
  });

  it("ne supprime une source morte qu'après confirmation", async () => {
    setup([src(1, "Morte")], [state(1, { lastArticleAt: null, perWeek: 0 })], {
      delete_source: () => true,
    });
    fireEvent.click(await screen.findByRole("button", { name: "Supprimer Morte" }));
    expect(invokeMock).not.toHaveBeenCalledWith("delete_source", expect.anything());
    fireEvent.click(screen.getByRole("button", { name: "Annuler" }));
    fireEvent.click(screen.getByRole("button", { name: "Supprimer Morte" }));
    fireEvent.click(screen.getByRole("button", { name: "Confirmer la suppression" }));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("delete_source", { id: 1 }));
  });

  it("affiche l'erreur si l'état ne se charge pas", async () => {
    invokeMock.mockRejectedValue("base occupée");
    render(<HealthView sources={[src(1, "A")]} onOpenSource={vi.fn()} onChanged={vi.fn()} />);
    expect((await screen.findByRole("alert")).textContent).toBe("base occupée");
    expect(screen.queryByText("Chargement…")).toBeNull();
  });
});

describe("textes de santé", () => {
  it("décrit le rythme et l'intervalle", () => {
    expect(describePace(null)).toBe("rythme pas encore connu");
    expect(describePace(0)).toBe("aucun article ces dernières semaines");
    expect(describePace(21)).toBe("environ 3 articles par jour");
    expect(describePace(2)).toBe("environ 2 articles par semaine");
    expect(describePace(0.25)).toBe("environ 1 article par mois");
    expect(describeInterval(30)).toBe("toutes les 30 minutes");
    expect(describeInterval(60)).toBe("toutes les heures");
  });

  it("une source jamais lue n'est pas muette", () => {
    const now = NOW * 1000;
    const never = src(1, "A", { lastFetchedAt: null });
    expect(silentSince(never, state(1, { lastArticleAt: null }), 30, now)).toBeNull();
    expect(silentSince(src(1, "A"), undefined, 30, now)).toBeNull();
    expect(silentSince(src(1, "A"), state(1), 30, now)).toBeNull();
    expect(silentSince(src(1, "A"), state(1, { lastArticleAt: null }), 30, now)).toBe(
      NOW - 400 * DAY,
    );
  });
});
