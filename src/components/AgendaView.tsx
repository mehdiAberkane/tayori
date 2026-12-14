import { useCallback, useEffect, useRef, useState } from "react";
import {
  getAgenda,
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

/** Vue « Agenda » : les épisodes d'animes de la semaine, jour par jour. */
export function AgendaView() {
  const [agenda, setAgenda] = useState<Agenda | null>(null);
  const [remindedOnly, setRemindedOnly] = useState(false);
  const [error, setError] = useState<string | null>(null);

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
      <li key={release.id} className="flex items-baseline gap-3 py-1.5 text-sm">
        <time className="w-12 shrink-0 tabular-nums text-zinc-500">{formatTime(release.airsAt)}</time>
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
          <p className="truncate text-xs text-zinc-500">
            {[episodeLabel(release), release.altTitle].filter(Boolean).join(" · ")}
          </p>
        </div>
        <button
          type="button"
          aria-pressed={on}
          aria-label={`Me prévenir des sorties de ${release.title}`}
          onClick={() => void show(setReminder(release.seriesId, !on))}
          className={`shrink-0 rounded px-2 py-0.5 text-xs hover:bg-zinc-100 dark:hover:bg-zinc-900 ${
            on ? "font-medium text-amber-600" : "text-zinc-500"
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
        <p role="alert" className="text-sm text-red-600 dark:text-red-400">
          {problem}
        </p>
      )}
      {agenda && !agenda.enabled && (
        <div className="space-y-2 text-sm">
          <p>Les épisodes d'animes qui sortent cette semaine, avec une notification le jour J.</p>
          <p className="text-xs text-zinc-500">
            Une fois activé, Tayori demande la semaine à AniList (graphql.anilist.co) quatre fois par
            jour. AniList voit votre adresse IP, mais ni vos rappels ni vos sources.
          </p>
          <button
            type="button"
            onClick={() => void show(setAgendaEnabled(true))}
            className="rounded-md bg-sky-600 px-3 py-1.5 text-white"
          >
            Activer l'agenda
          </button>
        </div>
      )}
      {agenda?.enabled && (
        <>
          <div className="space-y-1 text-xs text-zinc-500">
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
            <p className="text-sm text-zinc-500">Aucune sortie cette semaine.</p>
          )}
          {days.map((day) => (
            <section key={day} aria-label={formatDay(day)}>
              <h3 className="text-sm font-semibold">{formatDay(day)}</h3>
              <ul className="divide-y divide-zinc-100 dark:divide-zinc-900">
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
                      className="shrink-0 text-xs text-zinc-500 hover:underline"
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
            className="text-xs text-zinc-500 hover:underline"
          >
            Couper l'agenda
          </button>
        </>
      )}
    </div>
  );
}
