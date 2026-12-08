import { describe, expect, it } from "vitest";
import { safeColor, unreadByCategory } from "./categories";

describe("unreadByCategory", () => {
  it("additionne les non lus des sources de chaque catégorie", () => {
    const sources = [
      { id: 1, categoryId: 10 },
      { id: 2, categoryId: 10 },
      { id: 3, categoryId: 20 },
      { id: 4, categoryId: null },
    ];
    const unread = new Map([
      [1, 3],
      [2, 4],
      [4, 1],
    ]);
    const result = unreadByCategory(sources, unread);
    expect(result.get(10)).toBe(7);
    expect(result.get(20)).toBe(0);
    expect(result.get(null)).toBe(1);
  });
});

describe("safeColor", () => {
  it("ne laisse passer que #rrggbb", () => {
    expect(safeColor("#3a86ff")).toBe("#3a86ff");
    expect(safeColor("red")).toBeUndefined();
    expect(safeColor("#fff; background:url(x)")).toBeUndefined();
    expect(safeColor(null)).toBeUndefined();
  });
});
