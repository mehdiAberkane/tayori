import { useEffect, useState } from "react";
import { getAppInfo, type AppInfo } from "./services/appInfo";

export default function App() {
  const [info, setInfo] = useState<AppInfo | null>(null);

  useEffect(() => {
    getAppInfo()
      .then(setInfo)
      .catch(() => setInfo(null));
  }, []);

  return (
    <main className="flex min-h-screen flex-col items-center justify-center gap-2">
      <h1 className="text-4xl font-semibold tracking-tight">Tayori</h1>
      <p className="text-zinc-500">便り · des nouvelles</p>
      {info && (
        <p className="text-xs text-zinc-400" data-testid="version">
          v{info.version}
        </p>
      )}
    </main>
  );
}
