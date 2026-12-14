const dateFormat = new Intl.DateTimeFormat("fr-FR", {
  day: "numeric",
  month: "short",
  year: "numeric",
});

/** Date courte à partir de secondes Unix ; vide si inconnue. */
export function formatDate(seconds: number | null): string {
  if (seconds === null || !Number.isFinite(seconds)) return "";
  return dateFormat.format(new Date(seconds * 1000));
}

const dayFormat = new Intl.DateTimeFormat("fr-FR", {
  weekday: "long",
  day: "numeric",
  month: "long",
});

/** Jour en toutes lettres (« lundi 14 décembre ») à partir de « AAAA-MM-JJ ». */
export function formatDay(day: string): string {
  // À midi, heure locale : aucun fuseau ne fait changer de jour.
  const date = new Date(`${day}T12:00:00`);
  return Number.isNaN(date.getTime()) ? day : dayFormat.format(date);
}

/** Jour local « AAAA-MM-JJ » d'une date en secondes Unix. */
export function localDay(seconds: number): string {
  const d = new Date(seconds * 1000);
  const two = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
}

const timeFormat = new Intl.DateTimeFormat("fr-FR", { hour: "2-digit", minute: "2-digit" });

/** Heure locale (« 16:30 ») d'une date en secondes Unix. */
export function formatTime(seconds: number): string {
  return timeFormat.format(new Date(seconds * 1000));
}

const relativeFormat = new Intl.RelativeTimeFormat("fr-FR", { numeric: "auto" });

/** Date relative (« il y a 3 heures ») ; au-delà d'un mois, date courte. */
export function formatRelative(seconds: number | null, nowMs: number = Date.now()): string {
  if (seconds === null || !Number.isFinite(seconds)) return "";
  const diff = Math.round(seconds - nowMs / 1000);
  const abs = Math.abs(diff);
  if (abs < 60) return "à l'instant";
  if (abs < 3600) return relativeFormat.format(Math.round(diff / 60), "minute");
  if (abs < 86400) return relativeFormat.format(Math.round(diff / 3600), "hour");
  if (abs < 30 * 86400) return relativeFormat.format(Math.round(diff / 86400), "day");
  return formatDate(seconds);
}

/** Taille lisible (« 12,5 Mo »). */
export function formatBytes(bytes: number): string {
  const [value, unit] =
    bytes >= 1e9 ? [bytes / 1e9, "Go"] : bytes >= 1e6 ? [bytes / 1e6, "Mo"] : [bytes / 1e3, "Ko"];
  return `${value.toLocaleString("fr-FR", { maximumFractionDigits: 1 })} ${unit}`;
}

/** Vrai pour une adresse en HTTP : rien n'est chiffré. */
export function isInsecure(url: string): boolean {
  return url.trim().toLowerCase().startsWith("http:");
}

/** Texte d'avertissement d'une adresse en HTTP. */
export const INSECURE_NOTE =
  "Non chiffré (HTTP) : quelqu'un sur le réseau peut voir ou modifier ce flux.";

/** Nom d'hôte d'une adresse, pour l'afficher sans tout le chemin. */
export function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}
