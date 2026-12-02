// Address of the built-in web pages (screens and the designer) for the iframe of the centre area.

import { isTauri } from "./api";

/**
 * Base address of the pages. Inside Tauri the pages come from its own scheme:
 * `http://crab.localhost` on Windows, `crab://localhost` elsewhere. Outside Tauri
 * (a browser or the dev server) it is the running `crablogic-web`.
 */
export function pageBase(tauri: boolean, platform: string): string {
  if (!tauri) return "http://127.0.0.1:8080";
  return /win/i.test(platform) ? "http://crab.localhost" : "crab://localhost";
}

/** The base for this window, from the runtime and the platform the browser reports. */
export function currentPageBase(): string {
  const platform =
    typeof navigator === "undefined" ? "" : `${navigator.platform} ${navigator.userAgent}`;
  return pageBase(isTauri(), platform);
}
