import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import type { ArticleView } from "../services/reader";
import { Reader } from "./Reader";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const LOAD = "Charger l'article entier";
const ALWAYS = "Toujours charger les articles entiers de cette source";

function setup(
  fullText: ArticleView["fullText"],
  over: {
    summary?: string;
    kind?: "feed" | "page" | "vuln";
    onAlwaysFull?: () => Promise<void>;
  } = {},
) {
  const view: ArticleView = {
    article: {
      id: 9,
      sourceId: 1,
      guid: null,
      url: "https://exemple.fr/billet",
      title: "Un billet",
      summary: over.summary ?? null,
      author: null,
      publishedAt: null,
      receivedAt: 1_765_000_000,
      isRead: true,
      isKept: false,
      sortAt: 1_765_000_000,
    },
    content: [],
    loadImages: false,
    summarizer: null,
    fullText,
  };
  return render(
    <Reader
      view={view}
      sourceName="Exemple"
      sourceKind={over.kind ?? "page"}
      onClose={vi.fn()}
      onFullArticle={vi.fn()}
      onAlwaysFull={over.onAlwaysFull ?? vi.fn(async () => {})}
    />,
  );
}

describe("Article sans contenu", () => {
  afterEach(() => {
    cleanup();
    vi.mocked(invoke).mockReset();
  });

  it("page suivie : dit qu'elle ne donne que les titres, et propose l'article dans le corps", () => {
    const { container } = setup("available");
    expect(screen.getByText(/ne donne que les titres/)).toBeTruthy();
    expect(screen.queryByText(/Le flux/)).toBeNull();
    // Un seul bouton, sous l'explication et non plus dans l'en-tête.
    const button = screen.getByRole("button", { name: LOAD });
    expect(container.querySelector(".reader-content")?.contains(button)).toBe(
      true,
    );
    expect(
      screen.getByText(/le site verra votre adresse IP et l'heure de lecture/),
    ).toBeTruthy();
    expect(invoke).not.toHaveBeenCalled();
  });

  it("flux sans contenu : la phrase parle du flux", () => {
    setup("available", { kind: "feed" });
    expect(
      screen.getByText("Le flux ne donne pas le contenu de cet article."),
    ).toBeTruthy();
    expect(screen.getByRole("button", { name: LOAD })).toBeTruthy();
  });

  it("sans adresse ou pour une base de vulnérabilités, rien n'est proposé", () => {
    setup("unavailable", { kind: "vuln" });
    expect(screen.queryByRole("button", { name: LOAD })).toBeNull();
    expect(screen.queryByRole("button", { name: ALWAYS })).toBeNull();
  });

  it("source déjà réglée : le dit, sans reproposer le réglage", () => {
    setup("automatic");
    expect(screen.getByText(/est activé pour cette source/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: ALWAYS })).toBeNull();
  });

  it("avec un extrait, le bouton reste dans l'en-tête", () => {
    const { container } = setup("available", { summary: "Un extrait" });
    expect(screen.getByText("Un extrait")).toBeTruthy();
    const button = screen.getByRole("button", { name: LOAD });
    expect(container.querySelector("header")?.contains(button)).toBe(true);
    expect(screen.queryByRole("button", { name: ALWAYS })).toBeNull();
  });

  it("dit que le réglage n'est pas enregistré", async () => {
    setup("available", {
      onAlwaysFull: () => Promise.reject("base verrouillée"),
    });
    fireEvent.click(screen.getByRole("button", { name: ALWAYS }));
    expect((await screen.findByRole("alert")).textContent).toContain(
      "base verrouillée",
    );
    expect(
      screen.getByRole<HTMLButtonElement>("button", { name: ALWAYS }).disabled,
    ).toBe(false);
  });
});
