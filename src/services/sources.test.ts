import { describe, expect, it } from "vitest";
import { describeRefresh } from "./sources";

describe("describeRefresh", () => {
  it("résume sans erreur", () => {
    expect(describeRefresh({ sources: [], newArticles: 0, failed: 0 })).toBe(
      "Actualisé : aucun nouvel article.",
    );
    expect(describeRefresh({ sources: [], newArticles: 1, failed: 0 })).toBe(
      "Actualisé : 1 nouvel article.",
    );
  });

  it("compte les sources en erreur", () => {
    expect(describeRefresh({ sources: [], newArticles: 5, failed: 2 })).toBe(
      "Actualisé : 5 nouveaux articles, 2 sources en erreur.",
    );
  });
});
