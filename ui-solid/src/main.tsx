import "@fontsource/roboto/400.css";
import "@fontsource/roboto/500.css";
import "./index.css";
import { render } from "@solidjs/web";
import { applyTheme, loadThemeChoice } from "@crab/shared/theme/apply";
import { isTauri } from "@crab/shared/api";
import { mockBench } from "@crab/shared/logic/mock";
import App from "./App";

// Apply the saved theme before the first render so the page does not flash.
applyTheme(loadThemeChoice());

// Browser benchmark: ?bench=N (1..2000) shows a large synthetic diagram in the mock.
if (!isTauri()) {
  const bench = Number(new URLSearchParams(window.location.search).get("bench"));
  if (Number.isInteger(bench) && bench >= 1 && bench <= 2000) mockBench(bench);
}

const rootElement = document.getElementById("root");
if (!rootElement) throw new Error("Element #root not found in index.html");

render(() => <App />, rootElement);
