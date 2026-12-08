import { useCallback, useEffect, useState } from "react";
import { AddSource } from "./components/AddSource";
import { SourceList } from "./components/SourceList";
import { getAppInfo, type AppInfo } from "./services/appInfo";
import { errorMessage, listSources, type Source } from "./services/sources";

export default function App() {
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [sources, setSources] = useState<Source[]>([]);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(() => {
    listSources()
      .then((list) => {
        setSources(list);
        setError(null);
      })
      .catch((err) => setError(errorMessage(err)));
  }, []);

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
        <h2 className="px-4 pt-2 text-xs font-semibold uppercase tracking-wide text-zinc-500">
          Sources
        </h2>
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
