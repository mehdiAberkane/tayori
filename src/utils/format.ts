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

/** Nom d'hôte d'une adresse, pour l'afficher sans tout le chemin. */
export function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}
