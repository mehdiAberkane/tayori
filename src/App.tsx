import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AddSource } from "./components/AddSource";
import { AgendaView } from "./components/AgendaView";
import { HighlightsView } from "./components/HighlightsView";
import { ArticleFeed } from "./components/ArticleFeed";
import { DigestView } from "./components/DigestView";
import { HealthView } from "./components/HealthView";
import { SettingsPanel } from "./components/SettingsPanel";
import { Sidebar, type SidebarPage } from "./components/Sidebar";
import { UpdatePanel } from "./components/UpdatePanel";
import { SavedSearches } from "./components/SavedSearches";
import {
  deleteSavedSearch,
  savedSearches,
  type SavedSearch,
  type SearchPreset,
} from "./services/searches";
import { useAppearance } from "./services/appearance";
import { onRefreshEvent, setOnline } from "./services/settings";
import { formatRelative } from "./utils/format";
import { getAppInfo, type AppInfo } from "./services/appInfo";
import {
  unreadCounts,
  type Scope,
  type UnreadCounts,
} from "./services/articles";
import { listCategories, type Category } from "./services/categories";
import {
  describeRefresh,
  errorMessage,
  listSources,
  refreshAllSources,
  refreshSource,
  type Source,
} from "./services/sources";
import { onSynced } from "./services/sync";

export default function App() {
  const appearance = useAppearance();
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [sources, setSources] = useState<Source[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [refreshStatus, setRefreshStatus] = useState<string | null>(null);
  const [counts, setCounts] = useState<UnreadCounts>({
    total: 0,
    bySource: [],
    kept: 0,
  });
  const [categories, setCategories] = useState<Category[]>([]);
  /** Périmètre affiché dans le fil. */
  const [selected, setSelected] = useState<Scope>({ kind: "all" });
  const [view, setView] = useState<"feed" | "add" | "settings" | SidebarPage>("feed");
  /** Actualisation en arrière-plan en cours (événements envoyés par Rust). */
  const [background, setBackground] = useState(false);
  const [online, setOnlineState] = useState(() => navigator.onLine);
  /** Incrémenté pour recharger le fil (après une actualisation). */
  const [reloadKey, setReloadKey] = useState(0);
  /** Change quand un passage en arrière-plan a apporté des articles. */
  const [arrivalsKey, setArrivalsKey] = useState(0);
  /** Changements reçus d'un autre ordinateur : les Réglages se relisent. */
  const [syncedKey, setSyncedKey] = useState(0);

  /** Recherches enregistrées, et celle à remettre dans le fil (TAY-66). */
  const [searches, setSearches] = useState<SavedSearch[]>([]);
  const [preset, setPreset] = useState<SearchPreset | null>(null);

  const countsAsked = useRef(0);
  const loadCounts = useCallback(() => {
    // Les réponses peuvent arriver dans le désordre : seule la dernière compte.
    const asked = ++countsAsked.current;
    unreadCounts()
      .then((c) => {
        if (asked === countsAsked.current) setCounts(c);
      })
      .catch(() => {
        // Les compteurs sont un confort : la liste reste utilisable sans eux.
      });
    // Leurs non-lus changent avec les autres compteurs.
    savedSearches()
      .then((list) => {
        if (asked === countsAsked.current) setSearches(list);
      })
      .catch(() => {});
  }, []);

  function openSearch(s: SavedSearch) {
    setSelected(s.scope);
    setView("feed");
    setPreset({
      search: s.search,
      exploitedOnly: s.exploitedOnly,
      productsOnly: s.productsOnly,
      nonce: Date.now(),
    });
  }

  function forgetSearch(s: SavedSearch) {
    deleteSavedSearch(s.id)
      .then(loadCounts)
      .catch((err) => setError(errorMessage(err)));
  }

  const refresh = useCallback(() => {
    listSources()
      .then((list) => {
        setSources(list);
        setError(null);
        // Une source supprimée ne reste pas choisie.
        setSelected((current) =>
          current.kind === "source" && !list.some((s) => s.id === current.id)
            ? { kind: "all" }
            : current,
        );
      })
      .catch((err) => setError(errorMessage(err)))
      .finally(() => setLoaded(true));
    listCategories()
      .then((list) => {
        setCategories(list);
        // Une catégorie supprimée ne reste pas choisie.
        setSelected((current) =>
          current.kind === "category" &&
          current.id !== null &&
          !list.some((c) => c.id === current.id)
            ? { kind: "all" }
            : current,
        );
      })
      .catch((err) => setError(errorMessage(err)));
    loadCounts();
  }, [loadCounts]);

  async function refreshAll() {
    if (!navigator.onLine) {
      setRefreshStatus("Hors ligne : impossible d'actualiser.");
      return;
    }
    setRefreshing(true);
    setRefreshStatus(null);
    try {
      setRefreshStatus(describeRefresh(await refreshAllSources()));
    } catch (err) {
      setRefreshStatus(errorMessage(err));
    } finally {
      setRefreshing(false);
      setReloadKey((k) => k + 1);
      refresh();
    }
  }

  useEffect(() => {
    getAppInfo()
      .then(setInfo)
      .catch(() => setInfo(null));
    refresh();
  }, [refresh]);

  // Changements reçus d'un autre ordinateur.
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    onSynced((items) => {
      if (items) setSyncedKey((k) => k + 1);
      setArrivalsKey((k) => k + 1);
      refresh();
    })
      .then((stop) => {
        if (cancelled) stop();
        else unlisten = stop;
      })
      .catch(() => {
        // Pas d'événements : la liste se met à jour à la prochaine actualisation.
      });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [refresh]);

  // Rust ne lance rien hors ligne : la fenêtre lui dit quand le réseau va et vient.
  useEffect(() => {
    const update = () => {
      setOnlineState(navigator.onLine);
      setOnline(navigator.onLine).catch(() => {
        // Sans réponse de Rust, l'actualisation reste en mode « en ligne ».
      });
    };
    update();
    window.addEventListener("online", update);
    window.addEventListener("offline", update);
    return () => {
      window.removeEventListener("online", update);
      window.removeEventListener("offline", update);
    };
  }, []);

  // Actualisation en arrière-plan : indicateur, puis, s'il y a des nouveautés,
  // un signal au fil, qui propose de les afficher sans perdre sa place.
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    onRefreshEvent((event) => {
      if (event.kind === "started") {
        setBackground(true);
      } else {
        setBackground(false);
        if (event.report.newArticles > 0) setArrivalsKey((k) => k + 1);
        refresh();
      }
    })
      .then((stop) => {
        if (cancelled) stop();
        else unlisten = stop;
      })
      .catch(() => {
        // Pas d'événements : les boutons « Actualiser » restent disponibles.
      });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [refresh]);

  const lastPass = useMemo(
    () =>
      sources.reduce<number | null>(
        (max, s) =>
          s.lastFetchedAt !== null && (max === null || s.lastFetchedAt > max)
            ? s.lastFetchedAt
            : max,
        null,
      ),
    [sources],
  );

  const unread = useMemo(
    () => new Map(counts.bySource.map((c) => [c.sourceId, c.count])),
    [counts],
  );

  const feedTitle =
    selected.kind === "source"
      ? (sources.find((s) => s.id === selected.id)?.title ?? "Source")
      : selected.kind === "category"
        ? selected.id === null
          ? "Sans catégorie"
          : (categories.find((c) => c.id === selected.id)?.name ?? "Catégorie")
        : selected.kind === "kept"
          ? "À lire plus tard"
          : "Tous les articles";

  // L'agenda ne dépend d'aucune source.
  const showAdd =
    view === "add" ||
    (view !== "settings" && view !== "agenda" && loaded && !error && sources.length === 0);

  function open(scope: Scope) {
    setSelected(scope);
    setView("feed");
  }

  return (
    <div className="flex h-full">
      {appearance.background && (
        <div
          className="backdrop-image"
          style={{ backgroundImage: `url("${appearance.background}")` }}
          aria-hidden
        />
      )}
      <aside className="flex w-72 shrink-0 flex-col border-r border-line bg-side">
        <header className="flex items-baseline gap-2 px-4 pt-4 pb-2">
          <h1 className="text-xl font-semibold tracking-tight">Tayori</h1>
          {info && (
            <p className="text-xs text-muted" data-testid="version">
              v{info.version}
            </p>
          )}
        </header>
        <div className="flex items-center justify-between px-4 pt-3">
          <h2 className="text-xs font-semibold uppercase tracking-wide text-muted">
            Sources
          </h2>
          <button
            type="button"
            onClick={refreshAll}
            disabled={refreshing || sources.length === 0}
            className="rounded px-2 py-0.5 text-xs text-link hover:bg-hover disabled:opacity-50"
          >
            {refreshing ? "Actualisation…" : "Tout actualiser"}
          </button>
        </div>
        <p role="status" className="px-4 text-xs text-muted">
          {!online
            ? "Hors ligne : actualisation en pause."
            : refreshing || background
              ? "Actualisation en cours…"
              : (refreshStatus ??
                (lastPass !== null
                  ? `Dernier passage ${formatRelative(lastPass)}`
                  : ""))}
        </p>
        <nav className="flex-1 overflow-y-auto" aria-label="Sources">
          {error ? (
            <p
              role="alert"
              className="p-4 text-sm text-danger"
            >
              {error}
            </p>
          ) : (
            <Sidebar
              sources={sources}
              categories={categories}
              unread={unread}
              total={counts.total}
              kept={counts.kept}
              selection={showAdd || view !== "feed" ? null : selected}
              onSelect={open}
              page={!showAdd && view !== "feed" && view !== "settings" ? view : null}
              onOpenPage={setView}
              onChanged={() => {
                refresh();
                setReloadKey((k) => k + 1);
              }}
            />
          )}
          {!error && (
            <SavedSearches
              searches={searches}
              onOpen={openSearch}
              onDelete={forgetSearch}
            />
          )}
        </nav>
        <div className="border-t border-line p-2">
          <UpdatePanel auto />
          <button
            type="button"
            onClick={() => setView("add")}
            className="w-full rounded-md px-2 py-1.5 text-left text-sm text-link hover:bg-hover"
          >
            + Ajouter une source
          </button>
          <button
            type="button"
            onClick={() => setView("settings")}
            className="w-full rounded-md px-2 py-1.5 text-left text-sm text-muted hover:bg-hover"
          >
            Réglages
          </button>
        </div>
      </aside>
      <main className="min-w-0 flex-1 overflow-hidden">
        {view === "settings" ? (
          <div className="scroll-area h-full">
            <SettingsPanel syncedKey={syncedKey} sources={sources} onChanged={refresh} appearance={appearance} />
          </div>
        ) : showAdd ? (
          <div className="scroll-area h-full">
            {sources.length === 0 && (
              <p className="px-6 pt-6 text-sm text-muted">
                Aucune source suivie : ajoutez l'adresse d'un site ou d'un flux
                pour commencer.
              </p>
            )}
            <AddSource
              categories={categories}
              onAdded={(source) => {
                open({ kind: "source", id: source.id });
                refresh();
                // Premiers articles de la nouvelle source, sans attendre « Tout actualiser ».
                refreshSource(source.id)
                  .catch(() => {
                    // L'erreur est gardée sur la source et affichée dans la liste.
                  })
                  .finally(() => {
                    setReloadKey((k) => k + 1);
                    refresh();
                  });
              }}
            />
          </div>
        ) : view === "highlights" ? (
          <div className="scroll-area h-full">
            <HighlightsView sources={sources} />
          </div>
        ) : view === "agenda" ? (
          <div className="scroll-area h-full">
            <AgendaView />
          </div>
        ) : view === "health" ? (
          <div className="scroll-area h-full">
            <HealthView
              sources={sources}
              onOpenSource={(id) => open({ kind: "source", id })}
              onChanged={() => {
                refresh();
                setReloadKey((k) => k + 1);
              }}
            />
          </div>
        ) : view === "digest" ? (
          <div className="scroll-area h-full">
            <DigestView
              categories={categories}
              onOpenCategory={open}
              onOpenSettings={() => setView("settings")}
            />
          </div>
        ) : (
          <ArticleFeed
            scope={selected}
            title={feedTitle}
            sources={sources}
            reloadKey={reloadKey}
            arrivalsKey={arrivalsKey}
            compact={appearance.appearance.compact}
            onReadChanged={loadCounts}
            preset={preset}
            onSearchSaved={loadCounts}
            onSourcesChanged={refresh}
          />
        )}
      </main>
    </div>
  );
}
