import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const strip = (text: string) => text.replace(/\/\*[\s\S]*?\*\//g, "");

/** Une seule barre de défilement, celle du contenu (TAY-75). */
describe("mise en page", () => {
  it("la fenêtre ne défile jamais : html, body et #root sont bornés", () => {
    const css = strip(readFileSync("src/index.css", "utf8"));
    const rule = css.match(/html,\s*body,\s*#root\s*\{([^}]*)\}/);
    expect(rule?.[1]).toMatch(/height:\s*100%/);
    expect(rule?.[1]).toMatch(/overflow:\s*hidden/);
    const area = css.match(/\.scroll-area\s*\{([^}]*)\}/)?.[1] ?? "";
    expect(area).toMatch(/overflow-y:\s*auto/);
    expect(area).toMatch(/scrollbar-gutter:\s*stable/);
  });

  it("l'application tient dans la fenêtre et chaque page défile seule", () => {
    const app = readFileSync("src/App.tsx", "utf8");
    expect(app).not.toContain("h-screen");
    expect(app).not.toMatch(/h-full overflow-y-auto/);
    expect(app.match(/scroll-area h-full/g)?.length).toBeGreaterThanOrEqual(6);
  });
});
