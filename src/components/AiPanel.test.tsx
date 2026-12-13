import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { AiPanel } from "./AiPanel";
import type { AiSettings } from "../services/summary";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

/** Faux côté Rust : garde les réglages, jamais la clé. */
function backend(start: Partial<AiSettings> = {}, models: string[] | Error = ["mistral:latest"]) {
  let s: AiSettings = { provider: "off", ollamaModel: "", hasClaudeKey: false, ...start };
  invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
    if (cmd === "get_ai_settings") return s;
    if (cmd === "update_ai_settings") return (s = { ...s, ...(args as Partial<AiSettings>) });
    if (cmd === "set_claude_key") {
      if (!(args as { key: string }).key.startsWith("sk-ant-")) throw "ce n'est pas une clé Claude";
      return (s = { ...s, hasClaudeKey: true });
    }
    if (cmd === "delete_claude_key") return (s = { ...s, hasClaudeKey: false });
    if (cmd === "list_ollama_models") {
      if (models instanceof Error) throw models;
      return models;
    }
    throw new Error(cmd);
  });
}

const choose = async (value: string) =>
  fireEvent.change(await screen.findByLabelText("Résumer les articles avec"), {
    target: { value },
  });

describe("AiPanel", () => {
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
  });

  it("est coupé par défaut et ne contacte pas Ollama", async () => {
    backend();
    render(<AiPanel />);
    const select = await screen.findByLabelText("Résumer les articles avec");
    expect((select as HTMLSelectElement).value).toBe("off");
    expect(invokeMock).not.toHaveBeenCalledWith("list_ollama_models");
  });

  it("choisit un modèle local", async () => {
    backend();
    render(<AiPanel />);
    await choose("ollama");
    expect(await screen.findByText(/Rien ne sort de ce PC/)).toBeTruthy();
    await screen.findByRole("option", { name: "mistral:latest" });
    fireEvent.change(screen.getByLabelText("Modèle"), { target: { value: "mistral:latest" } });
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("update_ai_settings", {
        provider: "ollama",
        ollamaModel: "mistral:latest",
      }),
    );
  });

  it("garde le modèle choisi et signale qu'Ollama est arrêté", async () => {
    backend({ provider: "ollama", ollamaModel: "ancien:7b" }, new Error("Ollama ne répond pas"));
    render(<AiPanel />);
    expect((await screen.findByRole("alert")).textContent).toBe("Ollama ne répond pas");
    expect((screen.getByLabelText("Modèle") as HTMLSelectElement).value).toBe("ancien:7b");
  });

  it("explique quoi faire sans modèle installé", async () => {
    backend({ provider: "ollama" }, []);
    render(<AiPanel />);
    expect(await screen.findByText(/ollama pull/)).toBeTruthy();
  });

  it("dit ce qui part chez Anthropic, range la clé et l'oublie", async () => {
    backend();
    render(<AiPanel />);
    await choose("claude");
    expect(await screen.findByText(/partent chez\s+Anthropic.*payant/)).toBeTruthy();
    const input = screen.getByLabelText("Clé d'API Claude") as HTMLInputElement;
    expect(input.type).toBe("password");

    fireEvent.change(input, { target: { value: "autre" } });
    fireEvent.click(screen.getByRole("button", { name: "Enregistrer la clé" }));
    expect((await screen.findByRole("alert")).textContent).toBe("ce n'est pas une clé Claude");

    fireEvent.change(input, { target: { value: "sk-ant-essai" } });
    fireEvent.click(screen.getByRole("button", { name: "Enregistrer la clé" }));
    expect(await screen.findByText(/enregistrée dans le coffre/)).toBeTruthy();
    expect(screen.queryByLabelText("Clé d'API Claude")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Supprimer la clé" }));
    expect(((await screen.findByLabelText("Clé d'API Claude")) as HTMLInputElement).value).toBe("");
  });
});
