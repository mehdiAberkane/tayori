import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { useAppearance, type Appearance } from "../services/appearance";
import { AppearancePanel } from "./AppearancePanel";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const base: Appearance = { palette: "base", mode: "system", compact: false };
const root = document.documentElement;

describe("AppearancePanel", () => {
  afterEach(cleanup);

  it("montre un aperçu au survol et n'enregistre qu'au clic", () => {
    root.dataset.theme = "dark";
    const onChange = vi.fn(async () => {});
    render(<AppearancePanel appearance={base} onChange={onChange} />);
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

  it("remet le thème choisi quand le focus, la souris ou l'utilisateur s'en va", async () => {
    vi.mocked(invoke).mockRejectedValue("hors de Tayori");
    function Host() {
      const { appearance, change } = useAppearance();
      return <AppearancePanel appearance={appearance} onChange={change} />;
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
    render(<AppearancePanel appearance={base} onChange={onChange} />);
    fireEvent.change(screen.getByLabelText("Clair ou sombre"), { target: { value: "light" } });
    expect(onChange).toHaveBeenLastCalledWith({ ...base, mode: "light" });
    fireEvent.click(screen.getByRole("checkbox"));
    expect(onChange).toHaveBeenLastCalledWith({ ...base, compact: true });
  });

  it("dit qu'un thème n'a qu'un mode, et montre un refus", async () => {
    const onChange = vi.fn().mockRejectedValue("base occupée");
    render(<AppearancePanel appearance={{ ...base, palette: "neon" }} onChange={onChange} />);
    expect(screen.getByText("« Néon » n'existe qu'en sombre.")).toBeTruthy();
    expect((screen.getByLabelText("Clair ou sombre") as HTMLSelectElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("checkbox"));
    await waitFor(() => expect(screen.getByRole("alert").textContent).toBe("base occupée"));
  });
});
