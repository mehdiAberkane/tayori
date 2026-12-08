import { render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import App from "./App";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (cmd: string) => {
    if (cmd === "get_app_info") return { name: "Tayori", version: "0.1.0" };
    throw new Error(`commande inattendue : ${cmd}`);
  }),
}));

describe("App", () => {
  afterEach(() => vi.clearAllMocks());

  it("affiche le nom de l'application", () => {
    render(<App />);
    expect(screen.getByRole("heading", { name: "Tayori" })).toBeTruthy();
  });

  it("affiche la version lue côté Rust", async () => {
    render(<App />);
    expect((await screen.findByTestId("version")).textContent).toBe("v0.1.0");
  });
});
