import React from "react";
import ReactDOM from "react-dom/client";
import "@fontsource/roboto/400.css";
import "@fontsource/roboto/500.css";
import "./index.css";
import App from "./App";
import { applyTheme, loadThemeChoice } from "@crab/shared/theme/apply";

// Apply the saved theme before the first render so the page does not flash.
applyTheme(loadThemeChoice());

const rootElement = document.getElementById("root");
if (!rootElement) throw new Error("Element #root not found in index.html");

ReactDOM.createRoot(rootElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
