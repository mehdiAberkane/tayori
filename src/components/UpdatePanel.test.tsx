import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { UpdatePanel } from "./UpdatePanel";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

const found = {
  version: "0.2.0",
  currentVersion: "0.1.0",
  notes: "- Nouveauté\n<img src=x onerror=alert(1)>",
};

describe("UpdatePanel", () => {
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
  });

  it("au lancement, propose la version trouvée avec ses notes en texte", async () => {
    invokeMock.mockResolvedValue(found);
    render(<UpdatePanel auto />);
    const region = await screen.findByRole("region", {
      name: "Mise à jour disponible",
    });
    expect(region.textContent).toContain(
      "Tayori 0.2.0 est disponible (vous avez la 0.1.0).",
    );
    expect(region.textContent).toContain("<img src=x onerror=alert(1)>");
    expect(region.querySelector("img")).toBeNull();
    expect(invokeMock).toHaveBeenCalledWith("check_update");
  });

  it("au lancement, reste muet si à jour ou en erreur", async () => {
    invokeMock.mockRejectedValue(new Error("hors ligne"));
    const { container } = render(<UpdatePanel auto />);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("check_update"),
    );
    expect(container.textContent).toBe("");
  });

  it("installe sur demande, et affiche un refus de signature", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "check_update") return found;
      if (cmd === "install_update")
        throw new Error("mise à jour refusée : signature invalide");
      throw new Error(cmd);
    });
    render(<UpdatePanel auto />);
    fireEvent.click(
      await screen.findByRole("button", { name: "Installer et redémarrer" }),
    );
    expect((await screen.findByRole("alert")).textContent).toContain(
      "signature invalide",
    );
    expect(screen.queryByRole("region")).toBeNull();
  });

  it("« Plus tard » masque la proposition", async () => {
    invokeMock.mockResolvedValue(found);
    render(<UpdatePanel auto />);
    fireEvent.click(await screen.findByRole("button", { name: "Plus tard" }));
    expect(screen.queryByRole("region")).toBeNull();
    expect(invokeMock).not.toHaveBeenCalledWith("install_update");
  });

  it("dans les réglages, cherche à la demande et dit quand c'est à jour", async () => {
    invokeMock.mockResolvedValue(null);
    render(<UpdatePanel />);
    expect(invokeMock).not.toHaveBeenCalled();
    fireEvent.click(
      screen.getByRole("button", { name: "Rechercher une mise à jour" }),
    );
    await waitFor(() =>
      expect(screen.getByRole("status").textContent).toBe("Tayori est à jour."),
    );
  });

  it("dans les réglages, affiche l'erreur de recherche", async () => {
    invokeMock.mockRejectedValue(new Error("forge injoignable"));
    render(<UpdatePanel />);
    fireEvent.click(
      screen.getByRole("button", { name: "Rechercher une mise à jour" }),
    );
    expect((await screen.findByRole("alert")).textContent).toContain(
      "forge injoignable",
    );
  });
});
