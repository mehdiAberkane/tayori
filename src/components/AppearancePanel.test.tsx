import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { useAppearance, type Appearance, type AppearanceControl } from "../services/appearance";
import { AppearancePanel } from "./AppearancePanel";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const base: Appearance = { palette: "base", mode: "system", compact: false, imageStrength: 100 };
const root = document.documentElement;
const image = "data:image/jpeg;base64,/9j/4AA=";

function control(over: Partial<AppearanceControl> = {}) {
  return {
    appearance: base,
    change: vi.fn(async () => {}),
    background: null,
    chooseBackground: vi.fn(async () => {}),
    removeBackground: vi.fn(async () => {}),
    ...over,
  };
}

describe("AppearancePanel", () => {
  afterEach(cleanup);

  it("montre un aperçu au survol et n'enregistre qu'au clic", () => {
    root.dataset.theme = "dark";
    const onChange = vi.fn(async () => {});
    render(<AppearancePanel control={control({ change: onChange })} />);
    expect(screen.getByRole("button", { name: "Thème de base" }).getAttribute("aria-pressed")).toBe(
      "true",
    );
    const paper = screen.getByRole("button", { name: "Papier" });
    fireEvent.mouseEnter(paper);
    expect(root.dataset).toMatchObject({ palette: "papier", theme: "light" });
    expect(onChange).not.toHaveBeenCalled();
    fireEvent.click(paper);
    expect(onChange).toHaveBeenCalledWith({ ...base, palette: "papier" });
  });

  it("Verre choisi après un aperçu reste affiché, même sans bureau flouté (TAY-74)", async () => {
    let saved: Appearance = { ...base, palette: "foret" };
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === "get_appearance") return saved;
      if (cmd === "set_appearance") return (saved = args as unknown as Appearance);
      if (cmd === "set_glass") return false;
      if (cmd === "get_background") return null;
      return undefined;
    });
    function Host() {
      return <AppearancePanel control={useAppearance()} />;
    }
    render(<Host />);
    await waitFor(() => expect(root.dataset.palette).toBe("foret"));
    const glass = screen.getByRole("button", { name: "Verre" });
    fireEvent.mouseEnter(glass);
    expect(root.dataset.palette).toBe("verre");
    fireEvent.click(glass);
    fireEvent.mouseLeave(screen.getByRole("group", { name: "Thème" }));
    await waitFor(() => expect(glass.getAttribute("aria-pressed")).toBe("true"));
    expect(root.dataset.palette).toBe("verre");
    expect(saved.palette).toBe("verre");
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_glass", { shown: true }));
    expect(root.dataset.glass).toBeUndefined();
    cleanup();
    vi.mocked(invoke).mockReset();
    localStorage.clear();
  });

  it("remet le thème choisi quand le focus, la souris ou l'utilisateur s'en va", async () => {
    vi.mocked(invoke).mockRejectedValue("hors de Tayori");
    function Host() {
      return <AppearancePanel control={useAppearance()} />;
    }
    const { unmount } = render(<Host />);
    await act(async () => {});
    const ocean = screen.getByRole("button", { name: "Océan" });
    const palette = () => root.dataset.palette;
    fireEvent.focus(ocean);
    expect(palette()).toBe("ocean");
    fireEvent.blur(ocean);
    expect(palette()).toBe("base");
    fireEvent.mouseEnter(ocean);
    expect(palette()).toBe("ocean");
    fireEvent.mouseLeave(screen.getByRole("group", { name: "Thème" }));
    expect(palette()).toBe("base");
    fireEvent.focus(ocean);
    unmount();
    expect(palette()).toBe("base");
  });

  it("règle le mode et la liste compacte", () => {
    const onChange = vi.fn(async () => {});
    render(<AppearancePanel control={control({ change: onChange })} />);
    fireEvent.change(screen.getByLabelText("Clair ou sombre"), { target: { value: "light" } });
    expect(onChange).toHaveBeenLastCalledWith({ ...base, mode: "light" });
    fireEvent.click(screen.getByRole("checkbox"));
    expect(onChange).toHaveBeenLastCalledWith({ ...base, compact: true });
  });

  it("dit qu'un thème n'a qu'un mode, et montre un refus", async () => {
    const onChange = vi.fn().mockRejectedValue("base occupée");
    render(<AppearancePanel
        control={control({ appearance: { ...base, palette: "neon" }, change: onChange })}
      />,
    );
    expect(screen.getByText("« Néon » n'existe qu'en sombre.")).toBeTruthy();
    expect((screen.getByLabelText("Clair ou sombre") as HTMLSelectElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("checkbox"));
    await waitFor(() => expect(screen.getByRole("alert").textContent).toBe("base occupée"));
  });

  it("choisit, règle et enlève l'image de fond", async () => {
    const none = control();
    const { rerender } = render(<AppearancePanel control={none} />);
    expect(screen.queryByRole("slider")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Choisir une image…" }));
    expect(none.chooseBackground).toHaveBeenCalled();
    await act(async () => {});

    const some = control({ background: image });
    rerender(<AppearancePanel control={some} />);
    fireEvent.change(screen.getByRole("slider"), { target: { value: "40" } });
    expect(some.change).toHaveBeenCalledWith({ ...base, imageStrength: 40 });
    fireEvent.click(screen.getByRole("button", { name: "Enlever l'image" }));
    await act(async () => {});
    expect(some.removeBackground).toHaveBeenCalled();
  });

  it("montre pourquoi une image est refusée, et qu'un thème n'en affiche pas", async () => {
    const chooseBackground = vi.fn().mockRejectedValue("fichier trop gros");
    render(
      <AppearancePanel
        control={control({
          appearance: { ...base, palette: "contraste" },
          background: image,
          chooseBackground,
        })}
      />,
    );
    expect(screen.queryByRole("slider")).toBeNull();
    expect(screen.getByText(/n'affiche pas d'image/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Changer l'image…" }));
    await waitFor(() => expect(screen.getByRole("alert").textContent).toBe("fichier trop gros"));
  });
});
