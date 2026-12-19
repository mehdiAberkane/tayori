import { useCallback, useEffect, useRef, useState } from "react";
import {
  getAgenda,
  loadSeriesCover,
  onAgendaEvent,
  openSeries,
  setAgendaEnabled,
  setReminder,
  type Agenda,
  type Release,
} from "../services/agenda";
import { errorMessage } from "../services/sources";
import { formatDay, formatRelative, formatTime, localDay } from "../utils/format";

function episodeLabel({ episode, episodes }: Release): string {
  if (episode === null) return "";
  if (episodes === null || episodes < episode) return `Épisode ${episode}`;
  return episode === episodes ? `Épisode ${episode}, le dernier` : `Épisode ${episode} sur ${episodes}`;
}

/**
 * Affiche de la série, à taille fixe pour que la ligne ne bouge pas. Les images
 * déjà reçues sont gardées dans `covers` le temps que la vue reste ouverte.
 */
function Cover({ release, covers }: { release: Release; covers: Map<number, string> }) {
  const { seriesId, hasCover } = release;
  const [src, setSrc] = useState(() => covers.get(seriesId) ?? null);
  useEffect(() => {
    if (!hasCover || covers.has(seriesId)) return;
    let alive = true;
    loadSeriesCover(seriesId)
      .then((data) => {
        if (typeof data !== "string" || !data.startsWith("data:image/")) return;
        covers.set(seriesId, data);
        if (alive) setSrc(data);
      })
      .catch(() => {
        // Pas d'affiche : l'emplacement reste vide, le titre suffit.
      });
    return () => {
      alive = false;
    };
  }, [seriesId, hasCover, covers]);
  return (
    <div data-testid="cover" className="h-12 w-9 shrink-0 overflow-hidden rounded bg-hover">
      {src && <img src={src} alt="" className="h-full w-full object-cover" />}
    </div>
  );
}

/** Vue « Agenda » : les épisodes d'animes de la semaine, jour par jour. */
export function AgendaView() {
  const [agenda, setAgenda] = useState<Agenda | null>(null);
  const [remindedOnly, setRemindedOnly] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [covers] = useState(() => new Map<number, string>());

  const asked = useRef(0);
  const show = useCallback(async (request: Promise<Agenda>) => {
    // Les réponses peuvent arriver dans le désordre : seule la dernière compte.
    const id = ++asked.current;
    setError(null);
    try {
      const result = await request;
      if (id === asked.current) setAgenda(result);
    } catch (err) {
      setError(errorMessage(err));
    }
  }, []);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    void show(getAgenda());
    onAgendaEvent(() => void show(getAgenda()))
      .then((stop) => {
        if (cancelled) stop();
        else unlisten = stop;
      })
      .catch(() => {
        // Sans événements, l'agenda se met à jour en revenant sur cette vue.
      });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [show]);

  const reminded = new Set(agenda?.reminders.map((r) => r.seriesId));
  const onlyReminded = remindedOnly && reminded.size > 0;
  const shown = (agenda?.releases ?? []).filter((r) => !onlyReminded || reminded.has(r.seriesId));
  const days = [...new Set(shown.map((r) => localDay(r.airsAt)))];
  // Rappels sans sortie cette semaine : sinon rien ne permettrait de les retirer.
  const absent = (agenda?.reminders ?? []).filter(
    (r) => !agenda?.releases.some((release) => release.seriesId === r.seriesId),
  );
  const problem = error ?? agenda?.error;

  function row(release: Release) {
    const on = reminded.has(release.seriesId);
    return (
      <li key={release.id} className="flex items-center gap-3 py-1.5 text-sm">
        <time className="w-12 shrink-0 tabular-nums text-muted">{formatTime(release.airsAt)}</time>
        <Cover release={release} covers={covers} />
        <div className="min-w-0 flex-1">
          <button
            type="button"
            onClick={() => {
              setError(null);
              openSeries(release.seriesId).catch((err) => setError(errorMessage(err)));
            }}
            title="Ouvrir la page AniList dans le navigateur"
            className="block max-w-full truncate text-left hover:underline"
          >
            {release.title}
          </button>
          <p className="truncate text-xs text-muted">
            {[episodeLabel(release), release.altTitle].filter(Boolean).join(" · ")}
          </p>
        </div>
        <button
          type="button"
          aria-pressed={on}
          aria-label={`Me prévenir des sorties de ${release.title}`}
          onClick={() => void show(setReminder(release.seriesId, !on))}
          className={`shrink-0 rounded px-2 py-0.5 text-xs hover:bg-hover ${
            on ? "font-medium text-warn" : "text-muted"
          }`}
        >
          {on ? "★ Rappel" : "☆ Me prévenir"}
        </button>
      </li>
    );
  }

  return (
    <div className="mx-auto max-w-3xl space-y-4 p-6">
      <h2 className="text-lg font-semibold">Agenda</h2>
      {problem && (
        <p role="alert" className="text-sm text-danger">
          {problem}
        </p>
      )}
      {agenda && !agenda.enabled && (
        <div className="space-y-2 text-sm">
          <p>Les épisodes d'animes qui sortent cette semaine, avec une notification le jour J.</p>
          <p className="text-xs text-muted">
            Une fois activé, Tayori demande la semaine à AniList (graphql.anilist.co) quatre fois par
            jour. AniList voit votre adresse IP, mais ni vos rappels ni vos sources.
          </p>
          <button
            type="button"
            onClick={() => void show(setAgendaEnabled(true))}
            className="rounded-md bg-accent px-3 py-1.5 text-on-accent"
          >
            Activer l'agenda
          </button>
        </div>
      )}
      {agenda?.enabled && (
        <>
          <div className="space-y-1 text-xs text-muted">
            <p>
              Heures de la première diffusion, dans votre fuseau : les plateformes peuvent publier
              plus tard. Les rappels du jour arrivent en une notification, à partir de 8 h.
            </p>
            <p role="status">
              {agenda.fetchedAt === null
                ? problem
                  ? ""
                  : "Chargement de la semaine…"
                : `Données AniList, reçues ${formatRelative(agenda.fetchedAt)}.`}
            </p>
          </div>
          {reminded.size > 0 && (
            <label className="flex items-center gap-2 text-sm">
              <input
                type="checkbox"
                checked={remindedOnly}
                onChange={(e) => setRemindedOnly(e.target.checked)}
              />
              Seulement mes rappels
            </label>
          )}
          {agenda.fetchedAt !== null && shown.length === 0 && (
            <p className="text-sm text-muted">Aucune sortie cette semaine.</p>
          )}
          {days.map((day) => (
            <section key={day} aria-label={formatDay(day)}>
              <h3 className="text-sm font-semibold">{formatDay(day)}</h3>
              <ul className="divide-y divide-line">
                {shown.filter((r) => localDay(r.airsAt) === day).map(row)}
              </ul>
            </section>
          ))}
          {agenda.fetchedAt !== null && absent.length > 0 && (
            <section aria-label="Rappels sans sortie cette semaine" className="space-y-1">
              <h3 className="text-sm font-semibold">Rappels sans sortie cette semaine</h3>
              <ul>
                {absent.map((r) => (
                  <li key={r.seriesId} className="flex items-baseline justify-between gap-3 text-sm">
                    <span className="min-w-0 truncate">{r.title}</span>
                    <button
                      type="button"
                      onClick={() => void show(setReminder(r.seriesId, false))}
                      aria-label={`Retirer le rappel de ${r.title}`}
                      className="shrink-0 text-xs text-muted hover:underline"
                    >
                      Retirer
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          )}
          <button
            type="button"
            onClick={() => void show(setAgendaEnabled(false))}
            className="text-xs text-muted hover:underline"
          >
            Couper l'agenda
          </button>
        </>
      )}
    </div>
  );
}
