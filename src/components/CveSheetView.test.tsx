import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { CveSheetView } from "./CveSheetView";
import type { Article } from "../services/articles";
import type { CveSheet } from "../services/cves";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

const art = (id: number, title: string, sourceId = 1): Article => ({
  id,
  sourceId,
  guid: null,
  url: null,
  title,
  summary: null,
  author: null,
  publishedAt: null,
  receivedAt: 1_765_000_000,
  isRead: false,
  isKept: false,
  sortAt: 1_765_000_000 + id * 86_400,
});

const sheet: CveSheet = {
  cve: "CVE-2021-44228",
  exploited: true,
  articles: [art(1, "Premier signalement"), art(2, "Avis de la NVD", 2)],
  severity: "critical",
  cvss: 10,
  epss: 0.97,
  products: [{ ecosystem: "maven", name: "log4j-core", range: "< 2.15.0" }],
};

function setup(answer: () => Promise<unknown>) {
  invokeMock.mockImplementation(async (cmd: string) => {
    if (cmd === "cve_sheet") return answer();
    throw new Error(`commande inattendue : ${cmd}`);
  });
  const props = { onBack: vi.fn(), onOpenArticle: vi.fn() };
  render(
    <CveSheetView
      cve="CVE-2021-44228"
      sourceNames={
        new Map([
          [1, "Blog"],
          [2, "NVD"],
        ])
      }
      {...props}
    />,
  );
  return props;
}

describe("CveSheetView", () => {
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
  });

  it("montre statut, scores, produits et chronologie", async () => {
    const { onBack, onOpenArticle } = setup(async () => sheet);
    expect(await screen.findByText("Exploitée")).toBeTruthy();
    expect(invokeMock).toHaveBeenCalledWith("cve_sheet", {
      cve: "CVE-2021-44228",
    });
    expect(screen.getByText(/10,0/)).toBeTruthy();
    expect(screen.getByText("log4j-core")).toBeTruthy();
    expect(screen.getByText("(< 2.15.0)")).toBeTruthy();
    const titles = screen.getAllByRole("listitem").map((li) => li.textContent);
    expect(
      titles.findIndex((t) => t?.includes("Premier signalement")),
    ).toBeLessThan(titles.findIndex((t) => t?.includes("Avis de la NVD")));
    expect(screen.getByText("NVD")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Avis de la NVD" }));
    expect(onOpenArticle).toHaveBeenCalledWith(sheet.articles[1]);
    fireEvent.click(
      screen.getByRole("button", { name: "← Retour à l'article" }),
    );
    expect(onBack).toHaveBeenCalled();
  });

  it("dit quand aucun article ne la cite, et montre une erreur", async () => {
    setup(async () => ({
      ...sheet,
      exploited: false,
      articles: [],
      products: [],
      severity: null,
      cvss: null,
      epss: null,
    }));
    expect(
      await screen.findByText("Aucun article ne la cite encore."),
    ).toBeTruthy();
    expect(screen.queryByText("Exploitée")).toBeNull();
    cleanup();
    setup(async () => {
      throw "identifiant CVE invalide";
    });
    expect((await screen.findByRole("alert")).textContent).toContain(
      "identifiant CVE invalide",
    );
  });
});
