import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { ProductsPanel } from "./ProductsPanel";
import type { Watchlist } from "../services/products";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

const empty: Watchlist = { products: [], projects: [], notify: true, missingEcosystems: [] };
const full: Watchlist = {
  products: [{ id: 1, label: "MariaDB" }],
  projects: [{ id: 2, name: "tayori", importedAt: 1_765_000_000, packages: 588 }],
  notify: true,
  missingEcosystems: ["rust", "npm"],
};

/** Réponses par commande ; une fonction est appelée, une erreur est levée. */
function setup(answers: Record<string, unknown>) {
  const onChanged = vi.fn();
  invokeMock.mockImplementation(async (cmd: string) => {
    if (!(cmd in answers)) throw new Error(cmd);
    const answer = answers[cmd];
    if (answer instanceof Error) throw answer.message;
    return typeof answer === "function" ? answer() : answer;
  });
  render(<ProductsPanel onChanged={onChanged} />);
  return onChanged;
}

describe("ProductsPanel", () => {
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
  });

  it("ajoute puis retire un produit", async () => {
    setup({
      get_watchlist: empty,
      add_product: { ...empty, products: full.products },
      delete_product: empty,
    });
    fireEvent.change(await screen.findByLabelText("Nom du produit"), {
      target: { value: "MariaDB" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Surveiller" }));
    const remove = await screen.findByRole("button", { name: "Ne plus surveiller MariaDB" });
    expect(invokeMock).toHaveBeenCalledWith("add_product", { name: "MariaDB" });
    fireEvent.click(remove);
    await waitFor(() => expect(screen.queryByText("MariaDB")).toBeNull());
    expect(invokeMock).toHaveBeenCalledWith("delete_product", { id: 1 });
  });

  it("importe un SBOM et dit ce qui a été gardé", async () => {
    let list = empty;
    setup({
      get_watchlist: () => list,
      import_sbom: () => {
        list = full;
        return { name: "tayori", packages: 588, ignored: 7 };
      },
    });
    fireEvent.click(await screen.findByRole("button", { name: "Importer un SBOM…" }));
    expect((await screen.findByRole("status")).textContent).toMatch(
      /tayori : 588 dépendances surveillées\. 7 composants ignorés/,
    );
    expect(invokeMock).toHaveBeenCalledWith("import_sbom", { projectId: null });
    expect(screen.getByRole("list", { name: "Projets surveillés" })).toBeTruthy();
  });

  it("met à jour et retire un projet ; une annulation ne dit rien", async () => {
    setup({ get_watchlist: full, import_sbom: null, delete_project: empty });
    fireEvent.click(await screen.findByRole("button", { name: "Mettre à jour le SBOM de tayori" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("import_sbom", { projectId: 2 }),
    );
    expect(screen.queryByRole("status")).toBeNull();
    const remove = screen.getByRole("button", {
      name: "Ne plus surveiller le projet tayori",
    }) as HTMLButtonElement;
    await waitFor(() => expect(remove.disabled).toBe(false));
    fireEvent.click(remove);
    await waitFor(() => expect(screen.queryByText(/588/)).toBeNull());
  });

  it("propose de suivre les avis GitHub manquants", async () => {
    let list = full;
    const onChanged = setup({
      get_watchlist: () => list,
      add_vuln_source: () => {
        list = { ...full, missingEcosystems: [] };
        return { id: 9 };
      },
      refresh_source: true,
    });
    expect(await screen.findByText(/Rust, npm/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Suivre ces avis" }));
    await waitFor(() => expect(screen.queryByText(/Rust, npm/)).toBeNull());
    for (const ecosystem of ["rust", "npm"]) {
      expect(invokeMock).toHaveBeenCalledWith("add_vuln_source", {
        provider: { kind: "github", ecosystem },
        categoryId: null,
      });
    }
    expect(onChanged).toHaveBeenCalled();
  });

  it("coupe les notifications et montre une erreur", async () => {
    setup({ get_watchlist: full, set_products_notify: null, add_product: new Error("déjà surveillé") });
    const notify = (await screen.findByLabelText(
      "Notifier quand un nouvel avis touche un de mes produits",
    )) as HTMLInputElement;
    fireEvent.click(notify);
    await waitFor(() => expect(notify.checked).toBe(false));
    fireEvent.change(screen.getByLabelText("Nom du produit"), { target: { value: "MariaDB" } });
    fireEvent.click(screen.getByRole("button", { name: "Surveiller" }));
    expect((await screen.findByRole("alert")).textContent).toBe("déjà surveillé");
  });
});
