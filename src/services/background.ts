import { invoke } from "@tauri-apps/api/core";

/** Plus grand côté gardé : assez pour un grand écran. */
const MAX_SIDE = 2560;
/** Taille acceptée par Rust (`background.rs`), en caractères d'adresse `data:`. */
const MAX_LENGTH = 2_000_000;
const QUALITIES = [0.85, 0.7, 0.5, 0.3];

export function getBackground(): Promise<string | null> {
  return invoke<string | null>("get_background");
}

/** Enregistre l'image réduite ; `null` l'enlève. */
export function setBackground(image: string | null): Promise<void> {
  return invoke<void>("set_background", { image });
}

/** Fait choisir une image et la réduit ; `null` si l'utilisateur annule. */
export async function pickBackground(): Promise<string | null> {
  const picked = await invoke<string | null>("pick_background");
  return picked === null ? null : shrink(picked);
}

/** Redessine l'image en JPEG borné : ses métadonnées (lieu, appareil) ne suivent pas. */
async function shrink(url: string): Promise<string> {
  const image = new Image();
  image.src = url;
  try {
    await image.decode();
  } catch {
    throw "cette image est illisible";
  }
  const scale = Math.min(1, MAX_SIDE / Math.max(image.naturalWidth, image.naturalHeight));
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(image.naturalWidth * scale));
  canvas.height = Math.max(1, Math.round(image.naturalHeight * scale));
  const context = canvas.getContext("2d");
  if (!context) throw "cette image est illisible";
  context.drawImage(image, 0, 0, canvas.width, canvas.height);
  for (const quality of QUALITIES) {
    const small = canvas.toDataURL("image/jpeg", quality);
    if (small.startsWith("data:image/jpeg") && small.length <= MAX_LENGTH) return small;
  }
  throw "cette image est trop lourde, même réduite";
}
