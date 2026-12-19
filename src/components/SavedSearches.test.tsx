import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { SavedSearches } from "./SavedSearches";
import type { SavedSearch } from "../services/searches";

const saved = (id: number, name: string, unread: number): SavedSearch => ({
  id,
  name,
  search: name.toLowerCase(),
  scope: { kind: "all" },
  exploitedOnly: false,
  productsOnly: false,
  unread,
});

describe("SavedSearches", () => {
  afterEach(cleanup);

  it("n'affiche rien sans recherche enregistrée", () => {
    const { container } = render(
      <SavedSearches searches={[]} onOpen={vi.fn()} onDelete={vi.fn()} />,
    );
    expect(container.textContent).toBe("");
  });

  it("liste les recherches avec leurs non-lus, les ouvre et les oublie", () => {
    const onOpen = vi.fn();
    const onDelete = vi.fn();
    const list = [saved(1, "Rust", 3), saved(2, "Tauri", 0)];
    render(
      <SavedSearches searches={list} onOpen={onOpen} onDelete={onDelete} />,
    );
    expect(screen.getByLabelText("3 non lus")).toBeTruthy();
    expect(screen.queryByLabelText("0 non lus")).toBeNull();
    fireEvent.click(screen.getByText("⌕ Tauri"));
    expect(onOpen).toHaveBeenCalledWith(list[1]);
    fireEvent.click(
      screen.getByRole("button", { name: "Oublier la recherche Rust" }),
    );
    expect(onDelete).toHaveBeenCalledWith(list[0]);
  });
});
