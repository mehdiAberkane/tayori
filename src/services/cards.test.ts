import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import {
  clearThumbnails,
  feedCards,
  loadThumbnail,
  setFeedCards,
} from "./cards";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

function packed(type = "image/png"): ArrayBuffer {
  const t = new TextEncoder().encode(type);
  const out = new Uint8Array(1 + t.length + 3);
  out[0] = t.length;
  out.set(t, 1);
  out.set([1, 2, 3], 1 + t.length);
  return out.buffer;
}

describe("cards", () => {
  afterEach(() => {
    invokeMock.mockReset();
    clearThumbnails();
  });

  it("lit et enregistre le choix des cartes", async () => {
    invokeMock.mockResolvedValue(true);
    expect(await feedCards()).toBe(true);
    await setFeedCards(false);
    expect(invokeMock).toHaveBeenLastCalledWith("set_feed_cards", {
      cards: false,
    });
  });

  it("garde les vignettes reçues, en nombre borné, et refuse ce qui n'est pas une image", async () => {
    invokeMock.mockImplementation(async () => packed());
    const first = await loadThumbnail(1);
    expect(first?.type).toBe("image/png");
    expect(await loadThumbnail(1)).toBe(first);
    expect(invokeMock).toHaveBeenCalledTimes(1);
    for (let id = 2; id <= 61; id++) await loadThumbnail(id);
    // La 1 est la plus ancienne : elle est partie, il faut la redemander.
    await loadThumbnail(1);
    expect(invokeMock).toHaveBeenCalledTimes(62);

    invokeMock.mockImplementation(async () => packed("image/svg+xml"));
    expect(await loadThumbnail(100)).toBeNull();
  });
});
