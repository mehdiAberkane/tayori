import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { AUTO_LOAD_DELAY_MS, FullArticle } from "./FullArticle";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);
const view = { article: { id: 9 }, fullText: "loaded" };

describe("FullArticle", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    invokeMock.mockResolvedValue(view);
  });
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    invokeMock.mockReset();
  });
  const wait = () => act(() => vi.advanceTimersByTimeAsync(AUTO_LOAD_DELAY_MS + 1));

  it("ne charge l'article entier qu'à la demande", async () => {
    const onLoaded = vi.fn();
    render(<FullArticle articleId={9} automatic={false} onLoaded={onLoaded} />);
    await wait();
    expect(invokeMock).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Charger l'article entier" }));
    expect(screen.getByRole<HTMLButtonElement>("button").disabled).toBe(true);
    await wait();
    expect(invokeMock).toHaveBeenCalledWith("load_full_article", { id: 9 });
    expect(onLoaded).toHaveBeenCalledWith(view);
  });

  it("charge seul si la source le demande, sauf article refermé aussitôt", async () => {
    const onLoaded = vi.fn();
    const first = render(<FullArticle articleId={9} automatic onLoaded={onLoaded} />);
    first.unmount();
    await wait();
    expect(invokeMock).not.toHaveBeenCalled();
    render(<FullArticle articleId={9} automatic onLoaded={onLoaded} />);
    await wait();
    expect(onLoaded).toHaveBeenCalledTimes(1);
  });

  it("dit pourquoi l'article n'est pas chargé, et permet de réessayer", async () => {
    invokeMock.mockRejectedValueOnce("le site a répondu avec l'erreur HTTP 403");
    const onLoaded = vi.fn();
    render(<FullArticle articleId={9} automatic={false} onLoaded={onLoaded} />);
    fireEvent.click(screen.getByRole("button"));
    await wait();
    expect(screen.getByRole("alert").textContent).toContain("erreur HTTP 403");
    fireEvent.click(screen.getByRole("button", { name: "Charger l'article entier" }));
    await wait();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(onLoaded).toHaveBeenCalledTimes(1);
  });

  it("n'envoie qu'une demande si la source passe en automatique pendant le chargement", async () => {
    let answer = (_: unknown) => {};
    invokeMock.mockReturnValue(new Promise((resolve) => (answer = resolve)));
    const onLoaded = vi.fn();
    const { rerender } = render(<FullArticle articleId={9} automatic={false} onLoaded={onLoaded} />);
    fireEvent.click(screen.getByRole("button"));
    rerender(<FullArticle articleId={9} automatic onLoaded={onLoaded} />);
    await wait();
    expect(invokeMock).toHaveBeenCalledTimes(1);
    await act(async () => answer(view));
    expect(onLoaded).toHaveBeenCalledTimes(1);
  });
});
