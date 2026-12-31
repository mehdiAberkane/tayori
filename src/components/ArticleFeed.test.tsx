import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { ArticleFeed, SEARCH_DEBOUNCE_MS } from "./ArticleFeed";
import { PAGE_SIZE, type Article } from "../services/articles";
import type { Source } from "../services/sources";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const invokeMock = vi.mocked(invoke);

const source: Source = {
  id: 1,
  feedUrl: "https://exemple.fr/feed",
  siteUrl: null,
  title: "Exemple",
  categoryId: null,
  lastFetchedAt: 1,
  lastError: null,
  createdAt: 0,
  refreshIntervalMinutes: null,
  consecutiveFailures: 0,
  kind: "feed",
  linkSelector: null,
};

const art = (id: number, isRead = false): Article => ({
  id,
  sourceId: 1,
  guid: null,
  url: `https://exemple.fr/${id}`,
  title: `Article ${id}`,
  summary: `Résumé ${id}`,
  author: null,
  publishedAt: null,
  receivedAt: 1_765_000_000,
  isRead,
  isKept: false,
  sortAt: 1_765_000_000 - id,
});

function routes(articles: Article[]) {
  invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
    if (cmd === "list_articles") return articles;
    if (cmd === "open_article" || cmd === "set_article_read") return true;
    if (cmd === "read_article") {
      const id = (args as { id: number }).id;
      const a = articles.find((x) => x.id === id)!;
      return { article: { ...a, isRead: true }, content: [], loadImages: true, summarizer: null };
    }
    if (cmd === "mark_all_read") return articles.length;
    if (cmd === "set_article_kept" || cmd === "set_article_triage") return true;
    if (cmd === "feed_cards") return false;
    if (cmd === "set_feed_cards") return null;
    throw new Error(`commande inattendue : ${cmd}`);
  });
}

/**
 * L'article 1, repris par deux autres sources : 11 mène à la même adresse, 12
 * n'a que le même titre. L'article 2 est seul.
 */
function group() {
  const of = (id: number): Article => ({
    ...art(id),
    groupId: 5,
    sources: 3,
    urlKey: id === 12 ? "autre.fr/annonce" : "exemple.fr/annonce",
  });
  routes([of(1), art(2)]);
  const others = invokeMock.getMockImplementation()!;
  invokeMock.mockImplementation(async (cmd, args) =>
    cmd === "list_article_twins" ? [of(11), of(12)] : others(cmd, args),
  );
}

const rows = () => within(screen.getByRole("listbox")).getAllByRole("option");
const shown = () => rows().map((o) => o.id);

function setup(props: Partial<Parameters<typeof ArticleFeed>[0]> = {}) {
  const onReadChanged = vi.fn();
  render(
    <ArticleFeed
      scope={{ kind: "all" }}
      title="Tous les articles"
      sources={[source]}
      reloadKey={0}
      onReadChanged={onReadChanged}
      {...props}
    />,
  );
  return onReadChanged;
}

describe("ArticleFeed", () => {
  afterEach(() => {
    cleanup();
    invokeMock.mockReset();
  });

  it("charge la première page de toutes les sources", async () => {
    routes([art(1), art(2)]);
    setup();
    expect(await screen.findByText("Article 1")).toBeTruthy();
    expect(screen.getAllByText("Exemple").length).toBeGreaterThan(0);
    expect(invokeMock).toHaveBeenCalledWith("list_articles", {
      scope: { kind: "all" },
      unreadOnly: false,
      before: null,
      limit: 200,
      search: null,
      since: null,
      exploitedOnly: false,
      productsOnly: false,
      pendingOnly: false,
    });
  });

  it("un clic lit l'article dans le lecteur et le marque lu", async () => {
    routes([art(7)]);
    const onReadChanged = setup();
    fireEvent.click(await screen.findByText("Article 7"));
    await waitFor(() => expect(onReadChanged).toHaveBeenCalled());
    expect(invokeMock).toHaveBeenCalledWith("read_article", { id: 7 });
    expect(screen.getByRole("article", { name: "Lecteur" })).toBeTruthy();
    expect(screen.queryByLabelText("non lu")).toBeNull();
    expect(invokeMock).not.toHaveBeenCalledWith("open_article", expect.anything());

    fireEvent.click(screen.getByRole("button", { name: "Fermer le lecteur" }));
    expect(screen.queryByRole("article", { name: "Lecteur" })).toBeNull();
  });

  it("ouvre la fiche d'une CVE citée puis revient à l'article", async () => {
    routes([art(7)]);
    const others = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === "read_article") {
        return { ...((await others(cmd, args)) as object), cves: ["CVE-2021-44228"] };
      }
      if (cmd === "cve_sheet") {
        return {
          cve: "CVE-2021-44228",
          exploited: true,
          articles: [art(7)],
          severity: null,
          cvss: null,
          epss: null,
          products: [],
        };
      }
      return others(cmd, args);
    });
    setup();
    fireEvent.click(await screen.findByText("Article 7"));
    fireEvent.click(await screen.findByRole("button", { name: "CVE-2021-44228" }));
    expect(await screen.findByRole("article", { name: "Fiche CVE-2021-44228" })).toBeTruthy();
    expect(screen.queryByRole("article", { name: "Lecteur" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "← Retour à l'article" }));
    expect(screen.getByRole("article", { name: "Lecteur" })).toBeTruthy();
  });

  it("passe en cartes et revient à la liste, en retenant le choix", async () => {
    routes([art(7)]);
    setup();
    await screen.findByText("Article 7");
    const button = screen.getByRole("button", { name: "Cartes" });
    expect(button.getAttribute("title")).toContain("adresse IP");
    fireEvent.click(button);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("set_feed_cards", { cards: true }),
    );
    const back = await screen.findByRole("button", { name: "Liste" });
    expect(back.getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(back);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("set_feed_cards", { cards: false }),
    );
  });

  it("v ouvre l'article d'origine dans le navigateur du système", async () => {
    routes([art(4)]);
    const onReadChanged = setup();
    await screen.findByText("Article 4");
    fireEvent.keyDown(window, { key: "v" });
    await waitFor(() => expect(onReadChanged).toHaveBeenCalled());
    expect(invokeMock).toHaveBeenCalledWith("open_article", { id: 4 });
  });

  it("m bascule lu / non lu", async () => {
    routes([art(3)]);
    setup();
    await screen.findByText("Article 3");
    fireEvent.keyDown(window, { key: "m" });
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("set_article_read", { id: 3, read: true }),
    );
  });

  it("le filtre « non lus seulement » est transmis à Rust", async () => {
    routes([art(1)]);
    setup();
    await screen.findByText("Article 1");
    fireEvent.click(screen.getByLabelText("Non lus seulement"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith(
        "list_articles",
        expect.objectContaining({ unreadOnly: true }),
      ),
    );
  });

  it("tout marquer comme lu pour la source affichée", async () => {
    routes([art(1), art(2)]);
    const onReadChanged = setup({ scope: { kind: "source", id: 1 }, title: "Exemple" });
    await screen.findByText("Article 1");
    fireEvent.click(screen.getByRole("button", { name: "Tout marquer comme lu" }));
    await waitFor(() => expect(onReadChanged).toHaveBeenCalled());
    expect(invokeMock).toHaveBeenCalledWith("mark_all_read", {
      scope: { kind: "source", id: 1 },
      search: null,
      since: null,
      exploitedOnly: false,
      productsOnly: false,
      pendingOnly: false,
    });
    expect(screen.queryAllByLabelText("non lu")).toHaveLength(0);
  });

  it("enregistre la recherche affichée sous un nom", async () => {
    routes([art(1)]);
    const others = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation(async (cmd, args) =>
      cmd === "save_search"
        ? { id: 1, unread: 0, ...(args as object), name: "Failles" }
        : others(cmd, args),
    );
    const onSearchSaved = vi.fn();
    setup({ scope: { kind: "source", id: 1 }, onSearchSaved });
    await screen.findByText("Article 1");
    expect(screen.queryByRole("button", { name: "Enregistrer la recherche" })).toBeNull();
    fireEvent.change(screen.getByLabelText("Rechercher dans les articles"), {
      target: { value: "CVE" },
    });
    fireEvent.click(await screen.findByRole("button", { name: "Enregistrer la recherche" }));
    const name = screen.getByLabelText("Nom de la recherche") as HTMLInputElement;
    expect(name.value).toBe("CVE");
    fireEvent.change(name, { target: { value: "Failles" } });
    fireEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
    await screen.findByText("Recherche « Failles » enregistrée.");
    expect(invokeMock).toHaveBeenCalledWith("save_search", {
      name: "Failles",
      scope: { kind: "source", id: 1 },
      search: "CVE",
      exploitedOnly: false,
      productsOnly: false,
    });
    expect(onSearchSaved).toHaveBeenCalled();
  });

  it("une recherche enregistrée ouverte remplace la recherche", async () => {
    routes([art(1)]);
    setup({
      preset: { search: "rust", exploitedOnly: false, productsOnly: false, nonce: 1 },
    });
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith(
        "list_articles",
        expect.objectContaining({ search: "rust" }),
      ),
    );
    expect((screen.getByLabelText("Rechercher dans les articles") as HTMLInputElement).value).toBe(
      "rust",
    );
  });

  it("avec une recherche et une période, seuls les résultats sont marqués", async () => {
    routes([art(1), art(2)]);
    setup();
    await screen.findByText("Article 1");
    fireEvent.change(screen.getByLabelText("Rechercher dans les articles"), {
      target: { value: "CVE" },
    });
    fireEvent.change(screen.getByLabelText("Période"), { target: { value: "7" } });
    // La recherche part après l'anti-rebond : on attend que la liste la reflète.
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith(
        "list_articles",
        expect.objectContaining({ search: "CVE" }),
      ),
    );
    fireEvent.click(screen.getByRole("button", { name: "Marquer les résultats comme lus" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith(
        "mark_all_read",
        expect.objectContaining({ scope: { kind: "all" }, search: "CVE" }),
      ),
    );
    const call = invokeMock.mock.calls.find(([c]) => c === "mark_all_read")!;
    const since = (call[1] as { since: number }).since;
    expect(Math.abs(since - (Date.now() / 1000 - 7 * 86400))).toBeLessThan(60);
  });

  describe("failles exploitées", () => {
    const kev: Source = { ...source, id: 2, kind: "vuln", title: "CISA KEV" };
    const certfr: Source = { ...source, feedUrl: "https://cert.cyber.gouv.fr/avis/feed/" };

    it("le filtre n'apparaît qu'avec une source de vulnérabilités", async () => {
      routes([art(1)]);
      setup();
      await screen.findByText("Article 1");
      expect(screen.queryByLabelText("Exploitées seulement")).toBeNull();
      cleanup();
      setup({ sources: [certfr] });
      await screen.findByText("Article 1");
      expect(screen.getByLabelText("Exploitées seulement")).toBeTruthy();
    });

    it("filtre la liste et limite « marquer comme lus » aux résultats", async () => {
      routes([art(1)]);
      setup({ sources: [source, kev] });
      await screen.findByText("Article 1");
      fireEvent.click(screen.getByLabelText("Exploitées seulement"));
      await waitFor(() =>
        expect(invokeMock).toHaveBeenCalledWith(
          "list_articles",
          expect.objectContaining({ exploitedOnly: true }),
        ),
      );
      fireEvent.click(
        await screen.findByRole("button", { name: "Marquer les résultats comme lus" }),
      );
      await waitFor(() =>
        expect(invokeMock).toHaveBeenCalledWith(
          "mark_all_read",
          expect.objectContaining({ exploitedOnly: true }),
        ),
      );
    });

    it("filtre sur mes produits", async () => {
      routes([]);
      setup({ sources: [kev] });
      fireEvent.click(screen.getByLabelText("Mes produits seulement"));
      expect(await screen.findByText(/Aucun avis reçu ne touche vos produits/)).toBeTruthy();
      expect(invokeMock).toHaveBeenCalledWith(
        "list_articles",
        expect.objectContaining({ productsOnly: true, exploitedOnly: false }),
      );
    });

    it("parmi mes produits, garde ce qui reste à traiter et note le suivi", async () => {
      routes([{ ...art(5), products: ["OpenSSL"] }]);
      setup({ sources: [kev] });
      expect(screen.queryByLabelText("À traiter seulement")).toBeNull();
      fireEvent.click(screen.getByLabelText("Mes produits seulement"));
      fireEvent.click(await screen.findByLabelText("À traiter seulement"));
      await waitFor(() =>
        expect(invokeMock).toHaveBeenCalledWith(
          "list_articles",
          expect.objectContaining({ productsOnly: true, pendingOnly: true }),
        ),
      );
      fireEvent.click(await screen.findByText("Article 5"));
      const group = await screen.findByRole("group", { name: "Suivi de l'avis" });
      fireEvent.click(within(group).getByRole("button", { name: "Corrigé" }));
      await waitFor(() =>
        expect(invokeMock).toHaveBeenCalledWith("set_article_triage", { id: 5, triage: "fixed" }),
      );
      await waitFor(() =>
        expect(
          within(group).getByRole("button", { name: "Corrigé" }).getAttribute("aria-pressed"),
        ).toBe("true"),
      );
    });

    it("dit quand aucun article ne cite une faille exploitée", async () => {
      routes([]);
      setup({ sources: [kev] });
      fireEvent.click(screen.getByLabelText("Exploitées seulement"));
      expect(
        await screen.findByText("Aucun article ne cite une faille exploitée connue."),
      ).toBeTruthy();
    });
  });

  it("états vides", async () => {
    routes([]);
    setup();
    expect(await screen.findByText(/Aucun article pour l'instant/)).toBeTruthy();
    fireEvent.click(screen.getByLabelText("Non lus seulement"));
    expect(await screen.findByText("Aucune nouveauté : tout est lu.")).toBeTruthy();
  });

  it("signale une source en erreur et une erreur de chargement", async () => {
    invokeMock.mockRejectedValue("la base est indisponible : relancez l'application");
    setup({ scope: { kind: "source", id: 1 }, sources: [{ ...source, lastError: "délai dépassé" }] });
    expect(await screen.findByText(/Dernière actualisation en échec : délai dépassé/)).toBeTruthy();
    expect((await screen.findByRole("alert")).textContent).toContain("base est indisponible");
  });

  it("une erreur d'ouverture est affichée", async () => {
    routes([art(1)]);
    setup();
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "open_article") throw "seules les adresses http et https sont ouvertes";
      return [art(1)];
    });
    await screen.findByText("Article 1");
    fireEvent.keyDown(window, { key: "v" });
    expect((await screen.findByRole("alert")).textContent).toBe(
      "seules les adresses http et https sont ouvertes",
    );
  });

  it("la recherche part après l'anti-rebond, avec la saisie telle quelle", async () => {
    routes([art(1)]);
    setup();
    await screen.findByText("Article 1");
    vi.useFakeTimers();
    try {
      const box = screen.getByLabelText("Rechercher dans les articles");
      fireEvent.change(box, { target: { value: "sécu" } });
      fireEvent.change(box, { target: { value: "sécurité \"NEAR(" } });
      const recherches = () =>
        invokeMock.mock.calls.filter(
          ([cmd, args]) => cmd === "list_articles" && (args as { search: unknown }).search,
        );
      expect(recherches()).toHaveLength(0);
      await act(async () => {
        vi.advanceTimersByTime(SEARCH_DEBOUNCE_MS);
      });
      expect(recherches()).toHaveLength(1);
      expect(recherches()[0][1]).toMatchObject({ search: "sécurité \"NEAR(" });
    } finally {
      vi.useRealTimers();
    }
  });

  it("une recherche sans résultat le dit", async () => {
    routes([]);
    setup();
    await screen.findByText(/Aucun article pour l'instant/);
    fireEvent.change(screen.getByLabelText("Rechercher dans les articles"), {
      target: { value: "introuvable" },
    });
    expect(await screen.findByText("Aucun article ne correspond à cette recherche.")).toBeTruthy();
  });

  it("/ place le curseur dans la recherche", async () => {
    routes([art(1)]);
    setup();
    await screen.findByText("Article 1");
    fireEvent.keyDown(window, { key: "/" });
    expect(document.activeElement).toBe(screen.getByLabelText("Rechercher dans les articles"));
  });

  it("la période est transmise à Rust", async () => {
    routes([art(1)]);
    setup();
    await screen.findByText("Article 1");
    fireEvent.change(screen.getByLabelText("Période"), { target: { value: "7" } });
    await waitFor(() => {
      const calls = invokeMock.mock.calls.filter(([c]) => c === "list_articles");
      const last = calls[calls.length - 1];
      const since = (last[1] as { since: number }).since;
      expect(Math.abs(since - (Date.now() / 1000 - 7 * 86400))).toBeLessThan(60);
    });
  });

  it("s garde l'article à lire plus tard", async () => {
    routes([art(5)]);
    const onReadChanged = setup();
    await screen.findByText("Article 5");
    fireEvent.keyDown(window, { key: "s" });
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("set_article_kept", { id: 5, kept: true }),
    );
    expect(await screen.findByLabelText("à lire plus tard")).toBeTruthy();
    expect(onReadChanged).toHaveBeenCalled();
  });

  it("la vue « à lire plus tard » a son état vide", async () => {
    routes([]);
    setup({ scope: { kind: "kept" }, title: "À lire plus tard" });
    expect(
      await screen.findByText("Aucun article gardé : appuyez sur s pour en garder un."),
    ).toBeTruthy();
  });

  describe("nouveaux articles arrivés en arrière-plan", () => {
    it("proposés dans un bandeau, sans recharger la liste ni perdre sa place", async () => {
      let served = [art(2), art(3)];
      invokeMock.mockImplementation(async (cmd: string) => {
        if (cmd === "list_articles") return served;
        throw new Error(cmd);
      });
      const { rerender } = render(
        <ArticleFeed
          scope={{ kind: "all" }}
          title="Tous"
          sources={[source]}
          reloadKey={0}
          arrivalsKey={0}
          onReadChanged={vi.fn()}
        />,
      );
      const list = await screen.findByRole("listbox", { name: "Articles" });
      fireEvent.keyDown(window, { key: "j" });
      fireEvent.keyDown(window, { key: "j" });
      const selected = () => list.querySelector('[aria-selected="true"]')?.id;
      expect(selected()).toBe("article-3");
      list.scrollTop = 120;

      served = [art(1), art(2), art(3)];
      rerender(
        <ArticleFeed
          scope={{ kind: "all" }}
          title="Tous"
          sources={[source]}
          reloadKey={0}
          arrivalsKey={1}
          onReadChanged={vi.fn()}
        />,
      );
      const banner = await screen.findByRole("button", { name: "1 nouvel article — Afficher" });
      // La liste est la même : mêmes lignes, même défilement, même sélection.
      expect(screen.getByRole("listbox", { name: "Articles" })).toBe(list);
      expect(screen.queryByText("Article 1")).toBeNull();
      expect(list.scrollTop).toBe(120);
      expect(selected()).toBe("article-3");

      fireEvent.click(banner);
      expect(await screen.findByText("Article 1")).toBeTruthy();
      expect(screen.queryByRole("button", { name: /nouvel article/ })).toBeNull();
    });

    it("rien de nouveau pour ce fil : pas de bandeau", async () => {
      routes([art(1), art(2)]);
      const { rerender } = render(
        <ArticleFeed
          scope={{ kind: "all" }}
          title="Tous"
          sources={[source]}
          reloadKey={0}
          onReadChanged={vi.fn()}
        />,
      );
      await screen.findByText("Article 1");
      rerender(
        <ArticleFeed
          scope={{ kind: "all" }}
          title="Tous"
          sources={[source]}
          reloadKey={0}
          arrivalsKey={1}
          onReadChanged={vi.fn()}
        />,
      );
      await waitFor(() =>
        expect(invokeMock.mock.calls.filter(([c]) => c === "list_articles")).toHaveLength(2),
      );
      expect(screen.queryByRole("button", { name: /nouve/ })).toBeNull();
    });

    it("un fil vide se remplit directement", async () => {
      let served: Article[] = [];
      invokeMock.mockImplementation(async (cmd: string) => {
        if (cmd === "list_articles") return served;
        throw new Error(cmd);
      });
      const props = {
        scope: { kind: "all" } as const,
        title: "Tous",
        sources: [source],
        reloadKey: 0,
        onReadChanged: vi.fn(),
      };
      const { rerender } = render(<ArticleFeed {...props} arrivalsKey={0} />);
      await screen.findByText(/Aucun article pour l'instant/);
      served = [art(1), art(2)];
      rerender(<ArticleFeed {...props} arrivalsKey={1} />);
      expect(await screen.findByText("Article 1")).toBeTruthy();
    });

    it("montre ce qui a été lu sur un autre ordinateur, sans recharger", async () => {
      let served = [art(1), art(2)];
      invokeMock.mockImplementation(async (cmd: string) => {
        if (cmd === "list_articles") return served;
        throw new Error(cmd);
      });
      const props = {
        scope: { kind: "all" } as const,
        title: "Tous",
        sources: [source],
        reloadKey: 0,
        onReadChanged: vi.fn(),
      };
      const { rerender } = render(<ArticleFeed {...props} arrivalsKey={0} />);
      const list = await screen.findByRole("listbox", { name: "Articles" });
      const row = () => document.getElementById("article-2")!.outerHTML;
      const before = row();
      served = [art(1), { ...art(2), isRead: true }];
      rerender(<ArticleFeed {...props} arrivalsKey={1} />);
      await waitFor(() => expect(row()).not.toBe(before));
      expect(screen.getByRole("listbox", { name: "Articles" })).toBe(list);
    });

    it("compte au plus une page", async () => {
      let served = [art(1000)];
      invokeMock.mockImplementation(async (cmd: string) => {
        if (cmd === "list_articles") return served;
        throw new Error(cmd);
      });
      const props = {
        scope: { kind: "all" } as const,
        title: "Tous",
        sources: [source],
        reloadKey: 0,
        onReadChanged: vi.fn(),
      };
      const { rerender } = render(<ArticleFeed {...props} arrivalsKey={0} />);
      await screen.findByText("Article 1000");
      served = Array.from({ length: PAGE_SIZE }, (_, i) => art(i + 1));
      rerender(<ArticleFeed {...props} arrivalsKey={1} />);
      expect(
        await screen.findByRole("button", {
          name: `${PAGE_SIZE} nouveaux articles ou plus — Afficher`,
        }),
      ).toBeTruthy();
    });
  });

  it("déplie et replie les autres sources d'une même annonce", async () => {
    group();
    setup();
    const badge = await screen.findByRole("button", { name: /3 sources en parlent/ });
    expect(screen.getAllByRole("button", { name: /sources en parlent/ })).toHaveLength(1);
    fireEvent.click(badge);
    await waitFor(() => 
      expect(shown()).toEqual(["article-1", "article-11", "article-12", "article-2"]),
    );
    expect(invokeMock).toHaveBeenCalledWith("list_article_twins", { id: 1 });
    expect(invokeMock).not.toHaveBeenCalledWith("read_article", expect.anything());
    expect(badge.getAttribute("aria-expanded")).toBe("true");
    fireEvent.keyDown(window, { key: "d" });
    await waitFor(() => expect(shown()).toEqual(["article-1", "article-2"]));
  });

  it("lire un article lit ses doublons de même adresse, pas les autres", async () => {
    group();
    setup();
    await screen.findByText("Article 1");
    fireEvent.keyDown(window, { key: "d" });
    await screen.findByText("Article 11");
    fireEvent.keyDown(window, { key: "j" });
    fireEvent.keyDown(window, { key: "m" });
    const read = () => rows().map((o) => o.dataset.read);
    await waitFor(() => expect(read()).toEqual(["true", "true", "false", "false"]));
    expect(invokeMock).toHaveBeenCalledWith("set_article_read", { id: 11, read: true });
    fireEvent.keyDown(window, { key: "m" });
    await waitFor(() => expect(read()).toEqual(["true", "false", "false", "false"]));
  });

  it("dit pourquoi les autres sources ne s'affichent pas", async () => {
    group();
    const before = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === "list_article_twins") throw "base occupée";
      return before(cmd, args);
    });
    setup();
    fireEvent.click(await screen.findByRole("button", { name: /3 sources/ }));
    expect((await screen.findByRole("alert")).textContent).toBe("base occupée");
  });

  it("exporte les articles affichés, avec les mêmes filtres", async () => {
    routes([art(1), art(2)]);
    const before = invokeMock.getMockImplementation()!;
    let answer: unknown = { articles: 2, truncated: false };
    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd !== "export_articles") return before(cmd, args);
      if (typeof answer === "string") throw answer;
      return answer;
    });
    setup({ scope: { kind: "kept" } });
    await screen.findByText("Article 1");
    fireEvent.click(screen.getByLabelText("Non lus seulement"));
    const button = () => screen.getByRole<HTMLButtonElement>("button", { name: "Exporter" });
    await waitFor(() => expect(button().disabled).toBe(false));
    fireEvent.click(button());
    expect((await screen.findByRole("status")).textContent).toBe("2 articles exportés.");
    expect(invokeMock).toHaveBeenCalledWith("export_articles", {
      filter: {
        scope: { kind: "kept" },
        unreadOnly: true,
        search: null,
        since: null,
        exploitedOnly: false,
        productsOnly: false,
        pendingOnly: false,
      },
      utcOffset: -new Date().getTimezoneOffset(),
    });
    answer = { articles: 500, truncated: true };
    fireEvent.click(button());
    expect((await screen.findByText(/500 articles les plus récents/)).textContent).toBeTruthy();
    // Fenêtre « Enregistrer » annulée : rien n'est annoncé.
    answer = null;
    fireEvent.click(button());
    await waitFor(() => expect(button().disabled).toBe(false));
    expect(screen.queryByRole("status")).toBeNull();
    answer = "écriture impossible";
    fireEvent.click(button());
    expect((await screen.findByRole("alert")).textContent).toBe("écriture impossible");
  });

  it("rien à exporter dans une liste vide", async () => {
    routes([]);
    setup();
    await screen.findByText(/Aucun article pour l'instant/);
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "Exporter" }).disabled).toBe(true);
  });

  it("active « Articles entiers » depuis un article vide, au clic seulement (TAY-76)", async () => {
    const empty = { ...art(1), summary: null };
    routes([empty]);
    const others = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation(async (cmd, args) => {
      if (cmd === "read_article")
        return { article: empty, content: [], loadImages: true, summarizer: null, fullText: "available" };
      if (cmd === "set_source_load_full") return true;
      if (cmd === "load_full_article")
        return {
          article: empty,
          content: [{ type: "text", text: "Tout le texte" }],
          loadImages: true,
          summarizer: null,
          fullText: "loaded",
        };
      return others(cmd, args);
    });
    const onSourcesChanged = vi.fn();
    render(
      <ArticleFeed
        scope={{ kind: "all" }}
        title="Tous"
        sources={[{ ...source, kind: "page" }]}
        reloadKey={0}
        onReadChanged={vi.fn()}
        onSourcesChanged={onSourcesChanged}
      />,
    );
    fireEvent.click(await screen.findByText("Article 1"));
    const always = await screen.findByRole("button", { name: /Toujours charger/ });
    expect(screen.getByText(/page suivie/)).toBeTruthy();
    const sent = () => invokeMock.mock.calls.map(([cmd]) => cmd);
    expect(sent()).not.toContain("set_source_load_full");
    expect(sent()).not.toContain("load_full_article");

    fireEvent.click(always);
    expect(await screen.findByText("Tout le texte")).toBeTruthy();
    expect(invokeMock).toHaveBeenCalledWith("set_source_load_full", { id: 1, load: true });
    expect(onSourcesChanged).toHaveBeenCalledTimes(1);
  });
});
