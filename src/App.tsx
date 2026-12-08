import { useCallback, useEffect, useMemo, useState } from "react";
import { AddSource } from "./components/AddSource";
import { ArticleFeed } from "./components/ArticleFeed";
import { SourceList } from "./components/SourceList";
import { getAppInfo, type AppInfo } from "./services/appInfo";
import { unreadCounts, type UnreadCounts } from "./services/articles";
import {
  describeRefresh,
  errorMessage,
  listSources,
  refreshAllSources,
  refreshSource,
  type Source,
} from "./services/sources";

export default function App() {
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [sources, setSources] = useState<Source[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [refreshStatus, setRefreshStatus] = useState<string | null>(null);
  const [counts, setCounts] = useState<UnreadCounts>({ total: 0, bySource: [] });
  /** Source affichée dans le fil, ou `null` pour « Tous ». */
  const [selected, setSelected] = useState<number | null>(null);
  const [adding, setAdding] = useState(false);
  /** Incrémenté pour recharger le fil (après une actualisation). */
  const [reloadKey, setReloadKey] = useState(0);

  const loadCounts = useCallback(() => {
    unreadCounts()
      .then(setCounts)
      .catch(() => {
        // Les compteurs sont un confort : la liste reste utilisable sans eux.
      });
  }, []);

  const refresh = useCallback(() => {
    listSources()
      .then((list) => {
        setSources(list);
        setError(null);
        // Une source supprimée ne reste pas choisie.
        setSelected((current) => (list.some((s) => s.id === current) ? current : null));
      })
      .catch((err) => setError(errorMessage(err)))
      .finally(() => setLoaded(true));
    loadCounts();
  }, [loadCounts]);

  async function refreshAll() {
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

  const unread = useMemo(
    () => new Map(counts.bySource.map((c) => [c.sourceId, c.count])),
    [counts],
  );

  const showAdd = adding || (loaded && !error && sources.length === 0);

  return (
    <div className="flex h-screen">
      <aside className="flex w-72 shrink-0 flex-col border-r border-zinc-200 dark:border-zinc-800">
        <header className="px-4 py-3">
          <h1 className="text-xl font-semibold tracking-tight">Tayori</h1>
          {info && (
            <p className="text-xs text-zinc-400" data-testid="version">
              v{info.version}
            </p>
          )}
        </header>
        <div className="px-2">
          <button
            type="button"
            onClick={() => {
              setSelected(null);
              setAdding(false);
            }}
            aria-current={selected === null && !showAdd ? "true" : undefined}
            className={`flex w-full items-baseline justify-between rounded-md px-2 py-1.5 text-left text-sm hover:bg-zinc-100 dark:hover:bg-zinc-900 ${
              selected === null && !showAdd ? "bg-zinc-100 dark:bg-zinc-900" : ""
            }`}
          >
            <span>Tous</span>
            {counts.total > 0 && (
              <span className="text-xs text-sky-600" aria-label={`${counts.total} non lus`}>
                {counts.total}
              </span>
            )}
          </button>
        </div>
        <div className="flex items-center justify-between px-4 pt-3">
          <h2 className="text-xs font-semibold uppercase tracking-wide text-zinc-500">Sources</h2>
          <button
            type="button"
            onClick={refreshAll}
            disabled={refreshing || sources.length === 0}
            className="rounded px-2 py-0.5 text-xs text-sky-600 hover:bg-zinc-100 disabled:opacity-50 dark:hover:bg-zinc-900"
          >
            {refreshing ? "Actualisation…" : "Tout actualiser"}
          </button>
        </div>
        <p role="status" className="px-4 text-xs text-zinc-500">
          {refreshStatus}
        </p>
        <nav className="flex-1 overflow-y-auto" aria-label="Sources">
          {error ? (
            <p role="alert" className="p-4 text-sm text-red-600 dark:text-red-400">
              {error}
            </p>
          ) : (
            <SourceList
              sources={sources}
              onChanged={() => {
                refresh();
                setReloadKey((k) => k + 1);
              }}
              selectedId={showAdd ? null : selected}
              onSelect={(id) => {
                setSelected(id);
                setAdding(false);
              }}
              unread={unread}
            />
          )}
        </nav>
        <div className="border-t border-zinc-200 p-2 dark:border-zinc-800">
          <button
            type="button"
            onClick={() => setAdding(true)}
            className="w-full rounded-md px-2 py-1.5 text-left text-sm text-sky-600 hover:bg-zinc-100 dark:hover:bg-zinc-900"
          >
            + Ajouter une source
          </button>
        </div>
      </aside>
      <main className="min-w-0 flex-1 overflow-hidden">
        {showAdd ? (
          <div className="h-full overflow-y-auto">
            {sources.length === 0 && (
              <p className="px-6 pt-6 text-sm text-zinc-500">
                Aucune source suivie : ajoutez l'adresse d'un site ou d'un flux pour commencer.
              </p>
            )}
            <AddSource
              onAdded={(source) => {
                setAdding(false);
                setSelected(source.id);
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
        ) : (
          <ArticleFeed
            sourceId={selected}
            sources={sources}
            reloadKey={reloadKey}
            onReadChanged={loadCounts}
          />
        )}
      </main>
    </div>
  );
}
