import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { AlertsPanel } from "./AlertsPanel";
import type { Keyword } from "../services/alerts";
import type { Source } from "../services/sources";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

const source: Source = {
  id: 3,
  feedUrl: "https://exemple.fr/feed",
  siteUrl: null,
  title: "Blog d'exemple",
  categoryId: null,
  lastFetchedAt: null,
  lastError: null,
  createdAt: 0,
  refreshIntervalMinutes: null,
  consecutiveFailures: 0,
  kind: "feed",
  linkSelector: null,
  notify: false,
};

const cve: Keyword = { id: 1, word: "CVE", mode: "watch", wholeWord: true, notify: true };

function backend(overrides: Record<string, unknown> = {}) {
  let keywords: Keyword[] = [cve];
  invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
    if (cmd in overrides) {
      const value = overrides[cmd];
      if (value instanceof Error) throw value.message;
      return value;
    }
    switch (cmd) {
      case "list_keywords":
        return keywords;
      case "add_keyword": {
        const a = args as { word: string; mode: "watch" | "mute"; wholeWord: boolean; notify: boolean };
        keywords = [...keywords, { id: 2, ...a, word: a.word.trim() }];
        return keywords;
      }
      case "delete_keyword":
        keywords = keywords.filter((k) => k.id !== (args as { id: number }).id);
        return keywords;
      case "list_categories":
        return [{ id: 5, name: "Sécurité", color: null, notify: false }];
      case "get_autostart":
        return false;
      case "set_autostart":
        return (args as { enabled: boolean }).enabled;
      case "set_source_notify":
      case "set_category_notify":
        return true;
      default:
        throw new Error(cmd);
    }
  });
}

describe("AlertsPanel", () => {
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
  });

  it("liste les mots-clés et en ajoute un masqué, sans notification", async () => {
    backend();
    render(<AlertsPanel sources={[source]} onChanged={vi.fn()} />);
    expect(await screen.findByText("« CVE »")).toBeTruthy();
    expect(screen.getByText("suivi · mot entier · notifie")).toBeTruthy();

    fireEvent.change(screen.getByLabelText("Mot-clé"), { target: { value: " sponsorisé " } });
    fireEvent.click(screen.getByLabelText("Notifier"));
    fireEvent.change(screen.getByLabelText("Rôle du mot-clé"), { target: { value: "mute" } });
    // « Notifier » n'a pas de sens pour un mot-clé masqué.
    expect((screen.getByLabelText("Notifier") as HTMLInputElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Ajouter" }));

    expect(await screen.findByText("« sponsorisé »")).toBeTruthy();
    expect(invokeMock).toHaveBeenCalledWith("add_keyword", {
      word: " sponsorisé ",
      mode: "mute",
      wholeWord: false,
      notify: false,
    });
    expect((screen.getByLabelText("Mot-clé") as HTMLInputElement).value).toBe("");
  });

  it("supprime un mot-clé", async () => {
    backend();
    render(<AlertsPanel sources={[]} onChanged={vi.fn()} />);
    fireEvent.click(await screen.findByRole("button", { name: "Supprimer le mot-clé CVE" }));
    expect(await screen.findByText("Aucun mot-clé.")).toBeTruthy();
    expect(invokeMock).toHaveBeenCalledWith("delete_keyword", { id: 1 });
  });

  it("affiche l'erreur d'un mot-clé refusé", async () => {
    backend({ add_keyword: new Error("ce mot-clé existe déjà") });
    render(<AlertsPanel sources={[]} onChanged={vi.fn()} />);
    fireEvent.change(await screen.findByLabelText("Mot-clé"), { target: { value: "CVE" } });
    fireEvent.click(screen.getByRole("button", { name: "Ajouter" }));
    expect((await screen.findByRole("alert")).textContent).toBe("ce mot-clé existe déjà");
  });

  it("règle les notifications par catégorie et par source, coupées par défaut", async () => {
    backend();
    const onChanged = vi.fn();
    render(<AlertsPanel sources={[source]} onChanged={onChanged} />);
    const category = (await screen.findByLabelText(
      "Notifier la catégorie Sécurité",
    )) as HTMLInputElement;
    const bySource = screen.getByLabelText("Notifier la source Blog d'exemple") as HTMLInputElement;
    expect(category.checked).toBe(false);
    expect(bySource.checked).toBe(false);

    fireEvent.click(category);
    await waitFor(() => expect(category.checked).toBe(true));
    expect(invokeMock).toHaveBeenCalledWith("set_category_notify", { id: 5, notify: true });

    fireEvent.click(bySource);
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    expect(invokeMock).toHaveBeenCalledWith("set_source_notify", { id: 3, notify: true });
  });

  it("active le lancement au démarrage", async () => {
    backend();
    render(<AlertsPanel sources={[]} onChanged={vi.fn()} />);
    const box = (await screen.findByLabelText(
      "Lancer Tayori au démarrage de Windows, dans la zone de notification",
    )) as HTMLInputElement;
    expect(box.checked).toBe(false);
    fireEvent.click(box);
    await waitFor(() => expect(box.checked).toBe(true));
    expect(invokeMock).toHaveBeenCalledWith("set_autostart", { enabled: true });
  });

  it("cache la case du démarrage quand elle n'est pas disponible", async () => {
    backend({ get_autostart: new Error("indisponible") });
    render(<AlertsPanel sources={[]} onChanged={vi.fn()} />);
    expect(await screen.findByText("« CVE »")).toBeTruthy();
    expect(screen.queryByLabelText("Lancer Tayori au démarrage de Windows, dans la zone de notification")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
