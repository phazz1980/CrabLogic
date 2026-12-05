import type { TelemetryConsent } from "./api";

/** The consent window is shown only while the user has not answered yet. */
export function shouldAskConsent(consent: TelemetryConsent | null): boolean {
  return consent === "unknown";
}
