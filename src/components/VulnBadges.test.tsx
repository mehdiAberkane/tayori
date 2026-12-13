import { cleanup, render } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { VulnBadges } from "./VulnBadges";

afterEach(cleanup);

/** Texte des pastilles, espaces insécables ramenées à des espaces simples. */
function badges(element: React.ReactElement): string[] {
  const { container } = render(element);
  return [...container.children].map((c) => (c.textContent ?? "").replace(/\s/g, " "));
}

it("un article ordinaire n'a aucune pastille", () => {
  expect(badges(<VulnBadges article={{}} detailed />)).toEqual([]);
});

it("montre l'exploitation et la sévérité avec son score", () => {
  const article = { exploited: true, severity: "critical", cvss: 9.8, epss: 0.01329 } as const;
  expect(badges(<VulnBadges article={article} />)).toEqual(["Exploitée", "Critique 9,8"]);
  cleanup();
  expect(badges(<VulnBadges article={article} detailed />)).toEqual([
    "Exploitée",
    "Critique 9,8",
    "EPSS 1,3 %",
  ]);
});

it("une sévérité sans score s'affiche seule", () => {
  expect(badges(<VulnBadges article={{ severity: "low", cvss: null }} />)).toEqual(["Faible"]);
});

it("signale les produits surveillés, nommés dans le lecteur", () => {
  const article = { products: ["tar 7.5.2 (Tayori)", "MariaDB"] };
  expect(badges(<VulnBadges article={article} />)).toEqual(["Vos produits"]);
  cleanup();
  expect(badges(<VulnBadges article={article} detailed />)).toEqual([
    "Vos produits : tar 7.5.2 (Tayori), MariaDB",
  ]);
});
