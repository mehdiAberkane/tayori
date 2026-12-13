import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { ArticleSummary } from "./ArticleSummary";
import type { Summary } from "../services/summary";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

const summary = (over: Partial<Summary> = {}): Summary => ({
  text: "Voilà.",
  truncated: false,
  provider: "ollama",
  ...over,
});

/** Résumé qui ne se termine que lorsque le test le décide. */
function pending() {
  let finish: (s: Summary) => void = () => {};
  invokeMock.mockImplementation((cmd) =>
    cmd === "summarize_article" ? new Promise((resolve) => (finish = resolve)) : Promise.resolve(),
  );
  return (s: Summary) => finish(s);
}

describe("ArticleSummary", () => {
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
  });

  it("résume l'article en un clic", async () => {
    invokeMock.mockResolvedValue(summary({ truncated: true }));
    render(<ArticleSummary articleId={9} provider="ollama" />);
    expect(invokeMock).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Résumer" }));
    expect(await screen.findByText("Voilà.")).toBeTruthy();
    expect(invokeMock.mock.calls).toEqual([["summarize_article", { articleId: 9 }]]);
    expect(screen.getByText(/seul son début a été lu/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Résumer à nouveau" })).toBeTruthy();
  });

  it("affiche en texte brut ce qu'une consigne cachée ferait écrire", async () => {
    const evil =
      '<img src="https://pirate.example/x"><script>alert(1)</script> [clic](https://pirate.example)';
    invokeMock.mockResolvedValue(summary({ text: evil }));
    const { container } = render(<ArticleSummary articleId={9} provider="ollama" />);
    fireEvent.click(screen.getByRole("button", { name: "Résumer" }));
    expect(await screen.findByText(evil)).toBeTruthy();
    expect(container.querySelector("img, script, a, iframe")).toBeNull();
    expect(invokeMock).toHaveBeenCalledTimes(1);
  });

  it("dit avant le clic si l'article sort du PC", () => {
    const { rerender } = render(<ArticleSummary articleId={9} provider="claude" />);
    expect(screen.getByRole("button").title).toMatch(/envoyés à Anthropic.*payant/);
    rerender(<ArticleSummary articleId={9} provider="ollama" />);
    expect(screen.getByRole("button").title).toMatch(/envoyé nulle part/);
  });

  it("annule et ignore un résultat tardif", async () => {
    const finish = pending();
    render(<ArticleSummary articleId={9} provider="claude" />);
    fireEvent.click(screen.getByRole("button", { name: "Résumer" }));
    expect(screen.getByRole("status").textContent).toBe("Résumé en cours…");
    fireEvent.click(screen.getByRole("button", { name: "Annuler le résumé" }));
    expect(invokeMock).toHaveBeenCalledWith("cancel_summary");
    finish(summary());
    await waitFor(() => expect(screen.getByRole("button", { name: "Résumer" })).toBeTruthy());
    expect(screen.queryByText("Voilà.")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("annule quand le lecteur se ferme, mais pas après la fin", async () => {
    pending();
    const first = render(<ArticleSummary articleId={9} provider="ollama" />);
    fireEvent.click(screen.getByRole("button"));
    first.unmount();
    expect(invokeMock).toHaveBeenCalledWith("cancel_summary");

    invokeMock.mockReset();
    invokeMock.mockResolvedValue(summary());
    const second = render(<ArticleSummary articleId={9} provider="ollama" />);
    fireEvent.click(screen.getByRole("button"));
    await screen.findByText("Voilà.");
    second.unmount();
    expect(invokeMock).not.toHaveBeenCalledWith("cancel_summary");
  });

  it("montre l'erreur et permet de recommencer", async () => {
    invokeMock.mockRejectedValue("Ollama ne répond pas");
    render(<ArticleSummary articleId={9} provider="ollama" />);
    fireEvent.click(screen.getByRole("button"));
    expect((await screen.findByRole("alert")).textContent).toBe("Ollama ne répond pas");
    expect(screen.getByRole("button", { name: "Résumer" })).toBeTruthy();
  });
});
