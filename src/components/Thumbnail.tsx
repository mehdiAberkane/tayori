import { useEffect, useState } from "react";
import { loadThumbnail } from "../services/cards";

/** Vignette d'une carte : demandée quand la carte est rendue (près de l'écran). */
export function Thumbnail({ articleId }: { articleId: number }) {
  const [src, setSrc] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let cancelled = false;
    let url: string | null = null;
    loadThumbnail(articleId)
      .then((blob) => {
        if (cancelled) return;
        if (!blob) return setFailed(true);
        url = URL.createObjectURL(blob);
        setSrc(url);
      })
      .catch(() => {
        if (!cancelled) setFailed(true);
      });
    return () => {
      cancelled = true;
      // La carte quitte la page : l'adresse blob: est rendue.
      if (url) URL.revokeObjectURL(url);
    };
  }, [articleId]);

  if (src)
    return (
      <img
        src={src}
        alt=""
        className="h-full w-full rounded-md object-cover"
        draggable={false}
      />
    );
  return (
    <div
      className="flex h-full w-full items-center justify-center rounded-md bg-hover text-xs text-muted"
      aria-hidden
    >
      {failed ? "Image indisponible" : ""}
    </div>
  );
}
