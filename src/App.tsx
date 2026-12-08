import { useCallback, useEffect, useState } from "react";
import { AddSource } from "./components/AddSource";
import { SourceList } from "./components/SourceList";
import { getAppInfo, type AppInfo } from "./services/appInfo";
import {
  describeRefresh,
  errorMessage,
  listSources,
  refreshAllSources,
  type Source,
} from "./services/sources";

export default function App() {
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [sources, setSources] = useState<Source[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [refreshStatus, setRefreshStatus] = useState<string | null>(null);

  const refresh = useCallback(() => {
    listSources()
      .then((list) => {
        setSources(list);
        setError(null);
      })
      .catch((err) => setError(errorMessage(err)));
  }, []);

  async function refreshAll() {
    setRefreshing(true);
    setRefreshStatus(null);
    try {
      setRefreshStatus(describeRefresh(await refreshAllSources()));
    } catch (err) {
      setRefreshStatus(errorMessage(err));
    } finally {
      setRefreshing(false);
      refresh();
    }
  }

  useEffect(() => {
    getAppInfo()
      .then(setInfo)
      .catch(() => setInfo(null));
    refresh();
  }, [refresh]);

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
        <div className="flex items-center justify-between px-4 pt-2">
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
            <SourceList sources={sources} onChanged={refresh} />
          )}
        </nav>
      </aside>
      <main className="flex-1 overflow-y-auto">
        <AddSource onAdded={refresh} />
      </main>
    </div>
  );
}
