import { useEffect, useState, type ReactNode } from "react";
import {
  adoptSourceAddress,
  describeInterval,
  describePace,
  describeReading,
  isFailing,
  neverRead,
  SILENT_CHOICES,
  silentSince,
  sourcesHealth,
  type SourceHealth,
} from "../services/health";
import { setSourceInterval } from "../services/settings";
import { deleteSource, errorMessage, refreshSource, type Source } from "../services/sources";
import { formatDate, formatRelative, hostOf, INSECURE_NOTE, isInsecure } from "../utils/format";

interface Props {
  sources: Source[];
  /** Ouvre le fil d'une source. */
  onOpenSource: (id: number) => void;
  /** Sources modifiées : tout recharger. */
  onChanged: () => void;
}

const ACTION = "shrink-0 rounded px-2 py-0.5 text-xs text-link hover:bg-hover disabled:opacity-50";

/** Santé des sources : celles qui demandent un geste d'abord, puis les autres. */
export function HealthView({ sources, onOpenSource, onChanged }: Props) {
  const [health, setHealth] = useState<ReadonlyMap<number, SourceHealth>>(new Map());
  const [loaded, setLoaded] = useState(false);
  const [silentDays, setSilentDays] = useState<number>(90);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);
  /** Source dont une action est en cours. */
  const [busy, setBusy] = useState<number | null>(null);
  const [confirming, setConfirming] = useState<number | null>(null);

  // Une actualisation ou un changement d'intervalle renouvelle `sources`.
  useEffect(() => {
    let cancelled = false;
    sourcesHealth()
      .then((list) => {
        if (cancelled) return;
        setHealth(new Map(list.map((h) => [h.sourceId, h])));
        setLoaded(true);
      })
      .catch((err) => {
        if (!cancelled) setError(errorMessage(err));
      });
    return () => {
      cancelled = true;
    };
  }, [sources]);

  async function run(id: number, action: () => Promise<string | null>) {
    setBusy(id);
    setError(null);
    setDone(null);
    try {
      setDone(await action());
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(null);
      onChanged();
    }
  }

  const retry = (source: Source) =>
    run(source.id, async () => {
      const report = await refreshSource(source.id);
      if (report.status === "failed") throw report.error;
      return report.status === "postponed"
        ? `Le site de « ${source.title} » demande d'attendre avant de revenir.`
        : `« ${source.title} » répond de nouveau.`;
    });

  const adopt = (source: Source) =>
    run(source.id, async () => {
      await adoptSourceAddress(source.id);
      // Vérifie tout de suite la nouvelle adresse ; un échec s'affiche sur la source.
      const report = await refreshSource(source.id);
      if (report.status === "failed") throw report.error;
      return `« ${source.title} » est suivie à sa nouvelle adresse.`;
    });

  const applyInterval = (source: Source, minutes: number) =>
    run(source.id, async () => {
      await setSourceInterval(source.id, minutes);
      return `« ${source.title} » : lue maintenant ${describeInterval(minutes)}.`;
    });

  const remove = (source: Source) =>
    run(source.id, async () => {
      await deleteSource(source.id);
      setConfirming(null);
      return `« ${source.title} » est supprimée.`;
    });

  function line(tone: string, text: ReactNode, action?: ReactNode) {
    return (
      <div className="flex items-baseline justify-between gap-3">
        <p className={`min-w-0 text-xs break-words ${tone}`}>{text}</p>
        {action}
      </div>
    );
  }

  function row(source: Source) {
    const h = health.get(source.id);
    const silent = silentSince(source, h, silentDays);
    const failing = isFailing(source);
    const last = h?.lastArticleAt ?? null;
    return (
      <li key={source.id} className="space-y-1 py-2.5">
        <div className="flex items-baseline justify-between gap-3">
          <button
            type="button"
            onClick={() => onOpenSource(source.id)}
            className="min-w-0 truncate text-left text-sm font-medium hover:underline"
          >
            {source.title}
          </button>
          <span className="shrink-0 text-xs text-muted">{hostOf(source.feedUrl)}</span>
        </div>
        <p className="text-xs text-muted">
          {[
            last === null ? "aucun article reçu" : `dernier article ${formatRelative(last)}`,
            h && describePace(h.perWeek),
            h && describeReading(h.reading),
            h && `lue ${describeInterval(h.intervalMinutes)}`,
          ]
            .filter(Boolean)
            .join(" · ")}
        </p>
        {source.movedTo &&
          line(
            "text-warn",
            <>
              Déplacée pour de bon vers <span className="break-all">{source.movedTo}</span>
            </>,
            <button
              type="button"
              className={ACTION}
              disabled={busy !== null}
              aria-label={`Adopter la nouvelle adresse de ${source.title}`}
              onClick={() => adopt(source)}
            >
              Adopter cette adresse
            </button>,
          )}
        {source.lastError &&
          line(
            "text-danger",
            failing
              ? `En panne depuis ${source.consecutiveFailures} passages : ${source.lastError}`
              : `Dernier passage en échec : ${source.lastError}`,
            <button
              type="button"
              className={ACTION}
              disabled={busy !== null}
              aria-label={`Réessayer ${source.title}`}
              onClick={() => retry(source)}
            >
              {busy === source.id ? "…" : "Réessayer"}
            </button>,
          )}
        {silent !== null &&
          line(
            "text-warn",
            last === null
              ? `Muette : rien reçu depuis son ajout, le ${formatDate(silent)}.`
              : `Muette depuis le ${formatDate(silent)}.`,
          )}
        {isInsecure(source.feedUrl) && line("text-warn", INSECURE_NOTE)}
        {neverRead(h) &&
          line(
            "text-muted",
            `Jamais lue : aucun de ses ${h!.reading!.received} articles des dernières semaines n'a été ouvert.`,
          )}
        {h?.suggestedMinutes != null &&
          line(
            "text-muted",
            `La lire ${describeInterval(h.suggestedMinutes)} conviendrait mieux à son rythme.`,
            <button
              type="button"
              className={ACTION}
              disabled={busy !== null}
              aria-label={`Appliquer l'intervalle conseillé à ${source.title}`}
              onClick={() => applyInterval(source, h.suggestedMinutes!)}
            >
              Appliquer
            </button>,
          )}
        {(failing || silent !== null || neverRead(h)) &&
          (confirming === source.id ? (
            <div className="flex flex-wrap items-center gap-2 text-xs">
              <span>Supprimer la source et tous ses articles ?</span>
              <button
                type="button"
                disabled={busy !== null}
                onClick={() => remove(source)}
                className="rounded bg-danger px-2 py-0.5 text-page"
              >
                Confirmer la suppression
              </button>
              <button
                type="button"
                onClick={() => setConfirming(null)}
                className="rounded px-2 py-0.5 text-muted"
              >
                Annuler
              </button>
            </div>
          ) : (
            <button
              type="button"
              onClick={() => setConfirming(source.id)}
              aria-label={`Supprimer ${source.title}`}
              className="text-xs text-danger hover:underline"
            >
              Supprimer la source…
            </button>
          ))}
      </li>
    );
  }

  const groups: [string, Source[]][] = [
    ["À corriger", []],
    ["À améliorer", []],
    ["En bonne santé", []],
  ];
  for (const source of sources) {
    const h = health.get(source.id);
    const broken =
      source.movedTo || source.lastError || silentSince(source, h, silentDays) !== null;
    const improvable =
      isInsecure(source.feedUrl) || h?.suggestedMinutes != null || neverRead(h);
    groups[broken ? 0 : improvable ? 1 : 2][1].push(source);
  }

  return (
    <div className="mx-auto max-w-3xl space-y-4 p-6">
      <div className="flex flex-wrap items-baseline justify-between gap-3">
        <h2 className="text-lg font-semibold">Santé des sources</h2>
        <label className="flex items-center gap-2 text-xs text-muted">
          Muette après
          <select
            value={silentDays}
            onChange={(e) => setSilentDays(Number(e.target.value))}
            className="rounded border border-field bg-panel px-1 py-1 text-fg"
          >
            {SILENT_CHOICES.map((c) => (
              <option key={c.days} value={c.days}>
                {c.label}
              </option>
            ))}
          </select>
        </label>
      </div>
      {error && (
        <p role="alert" className="text-sm text-danger">
          {error}
        </p>
      )}
      <p role="status" className="text-xs text-ok">
        {done}
      </p>
      {!loaded && !error && <p className="text-sm text-muted">Chargement…</p>}
      {loaded &&
        groups
          .filter(([, list]) => list.length > 0)
          .map(([label, list]) => (
            <section key={label} aria-label={label}>
              <h3 className="text-sm font-semibold">
                {label} <span className="font-normal text-muted">({list.length})</span>
              </h3>
              <ul className="divide-y divide-line">{list.map(row)}</ul>
            </section>
          ))}
    </div>
  );
}
