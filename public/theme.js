// Remet le dernier thème affiché avant le premier dessin de la page : sans lui,
// le thème de base apparaîtrait un instant. Fichier à part, car la CSP refuse
// les scripts dans la page. Le réglage, lui, est dans la base (TAY-42).
(function () {
  var shown = {};
  try {
    shown = JSON.parse(localStorage.getItem("tayori.appearance")).shown || {};
  } catch {
    // Rien de gardé, ou illisible : thème de base, dans le mode du système.
  }
  var known = /^[a-z]{1,20}$/;
  var dark = !window.matchMedia || window.matchMedia("(prefers-color-scheme: dark)").matches;
  var root = document.documentElement;
  root.dataset.palette = known.test(shown.palette || "") ? shown.palette : "base";
  root.dataset.theme =
    shown.theme === "light" || shown.theme === "dark" ? shown.theme : dark ? "dark" : "light";
})();
