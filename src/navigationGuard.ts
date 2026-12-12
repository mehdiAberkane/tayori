/**
 * La fenêtre ne quitte jamais l'application : un clic sur un lien vers une
 * autre origine est bloqué (les liens d'articles passent par Rust, qui les
 * ouvre dans le navigateur du système). Filet de sécurité si un lien était
 * un jour rendu sans son propre gestionnaire.
 */
export function installNavigationGuard(doc: Document = document): () => void {
  const block = (event: MouseEvent) => {
    const target = event.target instanceof Element ? event.target : null;
    const link = target?.closest("a[href]");
    if (link instanceof HTMLAnchorElement && link.origin !== doc.location.origin) {
      event.preventDefault();
    }
  };
  doc.addEventListener("click", block, true);
  doc.addEventListener("auxclick", block, true);
  return () => {
    doc.removeEventListener("click", block, true);
    doc.removeEventListener("auxclick", block, true);
  };
}

/**
 * Coupe le menu du navigateur embarqué (« Ouvrir dans une nouvelle fenêtre »,
 * « Actualiser »…). Il reste dans les champs de saisie, pour couper et coller.
 */
export function disableContextMenu(doc: Document = document): () => void {
  const block = (event: MouseEvent) => {
    const target = event.target instanceof Element ? event.target : null;
    if (!target?.closest("input, textarea")) event.preventDefault();
  };
  doc.addEventListener("contextmenu", block, true);
  return () => doc.removeEventListener("contextmenu", block, true);
}
