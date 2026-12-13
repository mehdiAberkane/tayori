import { useEffect, useState, type FormEvent } from "react";
import {
  addProduct,
  deleteProduct,
  deleteProject,
  getWatchlist,
  importSbom,
  setProductsNotify,
  type Watchlist,
} from "../services/products";
import { errorMessage, refreshSource } from "../services/sources";
import { plural } from "../services/transfer";
import { addVulnSource, ECOSYSTEMS } from "../services/vulns";
import { formatDate } from "../utils/format";

interface Props {
  /** Des sources ont été ajoutées : à recharger. */
  onChanged: () => void;
}

const button =
  "rounded border border-zinc-300 px-3 py-1 text-sm hover:bg-zinc-100 disabled:opacity-50 dark:border-zinc-700 dark:hover:bg-zinc-900";
const small =
  "shrink-0 rounded px-2 text-xs text-zinc-500 hover:bg-zinc-100 dark:hover:bg-zinc-900";

const ecosystemLabel = (id: string) => ECOSYSTEMS.find((e) => e.id === id)?.label ?? id;

/** Produits surveillés : noms donnés à la main et dépendances lues dans un SBOM. */
export function ProductsPanel({ onChanged }: Props) {
  const [list, setList] = useState<Watchlist | null>(null);
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState<string | null>(null);

  useEffect(() => {
    getWatchlist()
      .then(setList)
      .catch((err) => setError(errorMessage(err)));
  }, []);

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError(null);
    setStatus(null);
    try {
      await action();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  function add(event: FormEvent) {
    event.preventDefault();
    void run(async () => {
      setList(await addProduct(name));
      setName("");
    });
  }

  const importFile = (projectId: number | null) =>
    run(async () => {
      const report = await importSbom(projectId);
      if (!report) return;
      const ignored = report.ignored
        ? ` ${plural(report.ignored, "composant ignoré", "composants ignorés")} (pas un paquet reconnu).`
        : "";
      setStatus(
        `${report.name} : ${plural(report.packages, "dépendance surveillée", "dépendances surveillées")}.${ignored}`,
      );
      setList(await getWatchlist());
    });

  const followMissing = (ecosystems: string[]) =>
    run(async () => {
      try {
        for (const ecosystem of ecosystems) {
          const source = await addVulnSource({ kind: "github", ecosystem });
          // Premiers avis sans attendre ; une erreur reste affichée sur la source.
          refreshSource(source.id)
            .catch(() => {})
            .finally(onChanged);
        }
      } finally {
        setList(await getWatchlist());
        onChanged();
      }
    });

  const toggleNotify = (notify: boolean) =>
    run(async () => {
      await setProductsNotify(notify);
      setList((prev) => prev && { ...prev, notify });
    });

  const missing = list?.missingEcosystems ?? [];

  return (
    <section className="space-y-3" aria-label="Mes produits">
      <h3 className="font-medium">Mes produits</h3>
      <p className="text-xs text-zinc-500">
        Les avis de sécurité qui touchent ces produits sont mis en avant. La comparaison se fait sur
        ce PC : votre liste n'est envoyée à personne. Il faut suivre au moins une source de
        l'onglet « Vulnérabilités ».
      </p>
      {error && (
        <p role="alert" className="text-sm text-red-600 dark:text-red-400">
          {error}
        </p>
      )}
      {status && (
        <p role="status" className="text-sm text-emerald-700 dark:text-emerald-400">
          {status}
        </p>
      )}

      <form onSubmit={add} className="flex flex-wrap items-center gap-2 text-sm">
        <label className="sr-only" htmlFor="product-name">
          Nom du produit
        </label>
        <input
          id="product-name"
          type="text"
          autoComplete="off"
          maxLength={60}
          placeholder="MariaDB, Home Assistant…"
          value={name}
          onChange={(e) => setName(e.target.value)}
          className="min-w-0 flex-1 rounded-md border border-zinc-300 bg-transparent px-3 py-1.5 outline-none focus:border-sky-500 dark:border-zinc-700"
        />
        <button
          type="submit"
          disabled={busy || !name.trim()}
          className="rounded-md bg-sky-600 px-3 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-50"
        >
          Surveiller
        </button>
        <button type="button" disabled={busy} onClick={() => importFile(null)} className={button}>
          Importer un SBOM…
        </button>
      </form>

      {list && list.products.length > 0 && (
        <ul className="space-y-1 text-sm" aria-label="Produits surveillés">
          {list.products.map((p) => (
            <li key={p.id} className="flex items-center justify-between gap-2">
              <span className="min-w-0 truncate">{p.label}</span>
              <button
                type="button"
                disabled={busy}
                onClick={() => run(async () => setList(await deleteProduct(p.id)))}
                aria-label={`Ne plus surveiller ${p.label}`}
                className={`${small} hover:text-red-600`}
              >
                Supprimer
              </button>
            </li>
          ))}
        </ul>
      )}

      {list && list.projects.length > 0 && (
        <>
          <ul className="space-y-1 text-sm" aria-label="Projets surveillés">
            {list.projects.map((p) => (
              <li key={p.id} className="flex items-center justify-between gap-2">
                <span className="min-w-0 truncate">
                  {p.name}{" "}
                  <span className="text-xs text-zinc-500">
                    {plural(p.packages, "dépendance", "dépendances")} · SBOM du{" "}
                    {formatDate(p.importedAt)}
                  </span>
                </span>
                <span className="flex shrink-0">
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => importFile(p.id)}
                    aria-label={`Mettre à jour le SBOM de ${p.name}`}
                    className={small}
                  >
                    Mettre à jour…
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => run(async () => setList(await deleteProject(p.id)))}
                    aria-label={`Ne plus surveiller le projet ${p.name}`}
                    className={`${small} hover:text-red-600`}
                  >
                    Supprimer
                  </button>
                </span>
              </li>
            ))}
          </ul>
          <p className="text-xs text-zinc-500">
            Un avis n'est retenu que si la version du SBOM est touchée ou inconnue : mettez le SBOM
            à jour quand le projet change. Seuls les avis GitHub nomment les paquets avec leurs
            versions.
          </p>
        </>
      )}

      {missing.length > 0 && (
        <div className="flex flex-wrap items-center gap-2 rounded-md border border-amber-300 p-2 text-sm dark:border-amber-800">
          <span className="min-w-0 flex-1">
            Avis GitHub non suivis : {missing.map(ecosystemLabel).join(", ")}. Ces dépendances ne
            peuvent rien déclencher.
          </span>
          <button
            type="button"
            disabled={busy}
            onClick={() => followMissing(missing)}
            className={button}
          >
            Suivre ces avis
          </button>
        </div>
      )}

      {list && (
        <label className="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            className="h-4 w-4 accent-sky-600"
            checked={list.notify}
            disabled={busy}
            onChange={(e) => toggleNotify(e.target.checked)}
          />
          Notifier quand un nouvel avis touche un de mes produits
        </label>
      )}
    </section>
  );
}
