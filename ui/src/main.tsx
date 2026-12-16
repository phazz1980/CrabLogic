import React from "react";
import ReactDOM from "react-dom/client";
import "@fontsource/roboto/400.css";
import "@fontsource/roboto/500.css";
import "./index.css";
import App from "./App";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { PlotWindow } from "./components/PlotWindow";
import { applyTheme, loadThemeChoice } from "@crab/shared/theme/apply";
import { isTauri } from "@crab/shared/api";
import { mockBench } from "@crab/shared/logic/mock";

// Apply the saved theme before the first render so the page does not flash.
applyTheme(loadThemeChoice());

// Keep native text editing and let the editor's own context menus handle right clicks.
if (isTauri()) {
  document.addEventListener("contextmenu", (event) => {
    const target = event.target;
    if (target instanceof HTMLElement && (target.isContentEditable || target.matches("input, textarea"))) return;
    event.preventDefault();
  });
}

// Browser benchmark: ?bench=N (1..2000) shows a large synthetic diagram in the mock.
if (!isTauri()) {
  const bench = Number(new URLSearchParams(window.location.search).get("bench"));
  if (Number.isInteger(bench) && bench >= 1 && bench <= 2000) mockBench(bench);
}

const rootElement = document.getElementById("root");
if (!rootElement) throw new Error("Element #root not found in index.html");

ReactDOM.createRoot(rootElement).render(
  <React.StrictMode>
    {isTauri() && getCurrentWindow().label === "plots" ? <PlotWindow /> : <App />}
  </React.StrictMode>,
);
