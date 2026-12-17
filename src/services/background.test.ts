import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { pickBackground } from "./background";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

describe("pickBackground", () => {
  const draw = vi.fn();
  /** Longueur de l'image rendue pour une qualité. */
  let lengthAt: (quality: number) => number;

  beforeEach(() => {
    vi.stubGlobal(
      "Image",
      class {
        src = "";
        naturalWidth = 5120;
        naturalHeight = 2880;
        decode = async () => {
          if (this.src.includes("cassee")) throw new Error("illisible");
        };
      },
    );
    lengthAt = () => 1_000;
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      drawImage: draw,
    } as unknown as RenderingContext as never);
    vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockImplementation((_type, quality) =>
      "data:image/jpeg;base64,".padEnd(lengthAt(quality as number), "A"),
    );
  });
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    draw.mockReset();
  });
  const picks = (url: string | null) => vi.mocked(invoke).mockResolvedValue(url);

  it("réduit l'image à un JPEG de 2560 points au plus", async () => {
    picks("data:image/png;base64,AAAA");
    expect(await pickBackground()).toMatch(/^data:image\/jpeg/);
    expect(draw.mock.calls[0].slice(1)).toEqual([0, 0, 2560, 1440]);
  });

  it("baisse la qualité tant que l'image est trop lourde", async () => {
    picks("data:image/png;base64,AAAA");
    lengthAt = (quality) => (quality > 0.6 ? 3_000_000 : 1_500_000);
    expect((await pickBackground())?.length).toBe(1_500_000);
    lengthAt = () => 3_000_000;
    await expect(pickBackground()).rejects.toContain("trop lourde");
  });

  it("ne fait rien si on annule, et refuse une image cassée", async () => {
    picks(null);
    expect(await pickBackground()).toBeNull();
    expect(draw).not.toHaveBeenCalled();
    picks("data:image/png;base64,cassee");
    await expect(pickBackground()).rejects.toContain("illisible");
  });
});
