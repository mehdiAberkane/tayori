import { describe, expect, it } from "vitest";
import { formatBytes, formatRelative, isInsecure } from "./format";

const NOW = Date.UTC(2026, 11, 8, 12, 0, 0);
const s = NOW / 1000;

describe("formatRelative", () => {
  it("dit « à l'instant » pour moins d'une minute", () => {
    expect(formatRelative(s - 30, NOW)).toBe("à l'instant");
  });

  it("compte en minutes, heures puis jours", () => {
    expect(formatRelative(s - 5 * 60, NOW)).toBe("il y a 5 minutes");
    expect(formatRelative(s - 3 * 3600, NOW)).toBe("il y a 3 heures");
    expect(formatRelative(s - 86400, NOW)).toBe("hier");
    expect(formatRelative(s - 4 * 86400, NOW)).toBe("il y a 4 jours");
  });

  it("donne une date au-delà d'un mois, rien si inconnue", () => {
    expect(formatRelative(s - 60 * 86400, NOW)).toMatch(/2026/);
    expect(formatRelative(null, NOW)).toBe("");
  });
});

describe("isInsecure", () => {
  it("reconnaît une adresse en HTTP", () => {
    expect(isInsecure("http://exemple.fr/feed")).toBe(true);
    expect(isInsecure(" HTTP://exemple.fr")).toBe(true);
    expect(isInsecure("https://exemple.fr/feed")).toBe(false);
    expect(isInsecure("exemple.fr/http:")).toBe(false);
  });
});

describe("formatBytes", () => {
  it("choisit l'unité selon la taille", () => {
    expect(formatBytes(4096)).toBe("4,1 Ko");
    expect(formatBytes(12_582_912)).toBe("12,6 Mo");
    expect(formatBytes(2_000_000_000)).toBe("2 Go");
  });
});
