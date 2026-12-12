import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./index.css";
import { disableContextMenu, installNavigationGuard } from "./navigationGuard";

installNavigationGuard();
// Gardé en développement : il donne accès à l'inspecteur.
if (import.meta.env.PROD) disableContextMenu();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
