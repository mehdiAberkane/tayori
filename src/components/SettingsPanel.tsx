import { useEffect, useState } from "react";
import {
  getDatabaseSize,
  getSettings,
  INTERVAL_CHOICES,
  intervalLabel,
  KEEP_READ_CHOICES,
  setSourceInterval,
  updateSettings,
  type Settings,
} from "../services/settings";
import { errorMessage, type Source } from "../services/sources";
import { formatBytes } from "../utils/format";
import { AiPanel } from "./AiPanel";
import { AppearancePanel } from "./AppearancePanel";
import type { AppearanceControl } from "../services/appearance";
import { AlertsPanel } from "./AlertsPanel";
import { ProductsPanel } from "./ProductsPanel";
import { RulesPanel } from "./RulesPanel";
import { SyncPanel } from "./SyncPanel";
import { TransferPanel } from "./TransferPanel";
import { UpdatePanel } from "./UpdatePanel";

interface Props {
  sources: Source[];
  onChanged: () => void;
  appearance: AppearanceControl;
  /** Change quand un autre ordinateur a changé quelque chose. */
  syncedKey?: number;
}

/** Réglages : actualisation, conservation des articles lus, import / export et sauvegarde. */
export function SettingsPanel({ sources, onChanged, appearance, syncedKey = 0 }: Props) {
  const [settings, setSettings] = useState<Settings | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const [size, setSize] = useState<number | null>(null);

  useEffect(() => {
    getSettings()
      .then(setSettings)
      .catch((err) => setError(errorMessage(err)));
    // Simple information : son échec ne gêne pas les réglages.
    getDatabaseSize()
      .then(setSize)
      .catch(() => setSize(null));
  }, [syncedKey]);

  async function save(next: Settings) {
    setError(null);
    setSaved(false);
    try {
      setSettings(await updateSettings(next));
      setSaved(true);
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  async function saveSource(id: number, minutes: number | null) {
    setError(null);
    try {
      await setSourceInterval(id, minutes);
      onChanged();
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  return (
    <section className="mx-auto w-full max-w-screen-2xl space-y-6 p-6" aria-label="Réglages">
      <h2 className="text-lg font-semibold">Réglages</h2>
      {error && (
        <p role="alert" className="text-sm text-danger">
          {error}
        </p>
      )}
      {/* Deux colonnes sur grand écran : chaque bloc reste entier dans la sienne. */}
      <div
        data-testid="settings-columns"
        className="gap-12 xl:columns-2 [&>*]:mb-8 [&>*]:break-inside-avoid"
      >
        <AppearancePanel control={appearance} />
        {settings && (
          <div className="space-y-3">
            <label className="flex items-center justify-between gap-4 text-sm">
              Actualiser les sources toutes les
              <select
                value={settings.refreshIntervalMinutes}
                onChange={(e) =>
                  save({ ...settings, refreshIntervalMinutes: Number(e.target.value) })
                }
                className="rounded border border-field bg-panel px-2 py-1"
              >
                {INTERVAL_CHOICES.some((c) => c.minutes === settings.refreshIntervalMinutes) ? null : (
                  <option value={settings.refreshIntervalMinutes}>
                    {intervalLabel(settings.refreshIntervalMinutes)}
                  </option>
                )}
                {INTERVAL_CHOICES.map((c) => (
                  <option key={c.minutes} value={c.minutes}>
                    {c.label}
                  </option>
                ))}
              </select>
            </label>
            <label className="flex items-center justify-between gap-4 text-sm">
              Garder les articles lus
              <select
                value={settings.keepReadDays}
                onChange={(e) => save({ ...settings, keepReadDays: Number(e.target.value) })}
                className="rounded border border-field bg-panel px-2 py-1"
              >
                {KEEP_READ_CHOICES.some((c) => c.days === settings.keepReadDays) ? null : (
                  <option value={settings.keepReadDays}>{settings.keepReadDays} jours</option>
                )}
                {KEEP_READ_CHOICES.map((c) => (
                  <option key={c.days} value={c.days}>
                    {c.label}
                  </option>
                ))}
              </select>
            </label>
            <p className="text-xs text-muted">
              Les articles gardés « à lire plus tard » ne sont jamais supprimés. Pour les autres,
              Tayori garde les 2 000 plus récents de chaque source, et les non lus pendant 180 jours
              au moins (« Toujours » les garde aussi sans limite d'âge).
            </p>
            {size !== null && (
              <p className="text-xs text-muted">Taille de la base : {formatBytes(size)}.</p>
            )}
            <label className="flex items-center justify-between gap-4 text-sm">
              Toujours charger les images des articles
              <input
                type="checkbox"
                checked={settings.loadImages}
                onChange={(e) => save({ ...settings, loadImages: e.target.checked })}
              />
            </label>
            <p className="text-xs text-muted">
              Désactivé, les images d'un article ne sont demandées qu'avec le bouton « Charger les
              images » : sinon, les sites voient votre adresse IP et l'heure de lecture.
            </p>
            <label className="flex items-center justify-between gap-4 text-sm">
              Ne pas se présenter aux sites comme Tayori
              <input
                type="checkbox"
                checked={settings.genericUserAgent}
                onChange={(e) => save({ ...settings, genericUserAgent: e.target.checked })}
              />
            </label>
            <p className="text-xs text-muted">
              Les sites reçoivent un nom générique, plus difficile à recouper d'un site à l'autre. Ils
              voient toujours votre adresse IP, et certains peuvent refuser de répondre.
            </p>
            <p role="status" className="text-xs text-ok">
              {saved ? "Réglages enregistrés." : ""}
            </p>
          </div>
        )}

        {sources.length > 0 && (
          <div className="space-y-2">
            <h3 className="text-sm font-semibold">Intervalle par source</h3>
            <ul className="space-y-1">
              {sources.map((s) => (
                <li key={s.id} className="flex items-center justify-between gap-4 text-sm">
                  <span className="truncate">{s.title}</span>
                  <select
                    aria-label={`Intervalle de ${s.title}`}
                    value={s.refreshIntervalMinutes ?? ""}
                    onChange={(e) =>
                      saveSource(s.id, e.target.value ? Number(e.target.value) : null)
                    }
                    className="rounded border border-field bg-panel px-2 py-0.5 text-xs"
                  >
                    <option value="">Réglage général</option>
                    {INTERVAL_CHOICES.map((c) => (
                      <option key={c.minutes} value={c.minutes}>
                        {c.label}
                      </option>
                    ))}
                  </select>
                </li>
              ))}
            </ul>
          </div>
        )}

        <AiPanel />

        <ProductsPanel key={`products-${syncedKey}`} onChanged={onChanged} />

        <AlertsPanel key={`alerts-${syncedKey}`} sources={sources} onChanged={onChanged} />

        <RulesPanel key={`rules-${syncedKey}`} sources={sources} />

        <TransferPanel
          onChanged={() => {
            onChanged();
            appearance.reload();
            getSettings()
              .then(setSettings)
              .catch(() => {
                // Les réglages affichés seront rechargés à la prochaine ouverture.
              });
          }}
        />

        <SyncPanel onChanged={onChanged} />

        <UpdatePanel />
      </div>
    </section>
  );
}
