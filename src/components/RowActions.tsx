import type { ReactNode } from "react";

interface ButtonProps {
  /** Identifiant du panneau ouvert par le bouton. */
  id: string;
  /** Ce que les actions concernent, pour les lecteurs d'écran. */
  name: string;
  open: boolean;
  onToggle: () => void;
}

/** Bouton « ⋯ » d'une ligne de la colonne de gauche : ses actions ne prennent de place qu'ouvertes. */
export function RowActionsButton({ id, name, open, onToggle }: ButtonProps) {
  return (
    <button
      type="button"
      id={`${id}-button`}
      aria-expanded={open}
      aria-controls={open ? id : undefined}
      aria-label={`Actions de ${name}`}
      title="Actions"
      onClick={onToggle}
      className="w-6 shrink-0 rounded text-center text-sm text-zinc-400 hover:text-zinc-900 dark:hover:text-zinc-100"
    >
      ⋯
    </button>
  );
}

interface PanelProps {
  id: string;
  name: string;
  onClose: () => void;
  children: ReactNode;
}

/** Les actions, sous la ligne : la colonne est trop étroite pour les mettre à côté du nom. */
export function RowActionsPanel({ id, name, onClose, children }: PanelProps) {
  return (
    <div
      id={id}
      role="group"
      aria-label={`Actions de ${name}`}
      onKeyDown={(e) => {
        if (e.key !== "Escape") return;
        onClose();
        document.getElementById(`${id}-button`)?.focus();
      }}
      className="flex flex-wrap items-center gap-x-3 gap-y-1 py-1 text-xs text-zinc-500"
    >
      {children}
    </div>
  );
}
