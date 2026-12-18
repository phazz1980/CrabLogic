const key = (version: string) => `crablogic:skip-update:${version}`;

/** Exact releases only: skipping one version does not hide a different release. */
export function isSkippedUpdate(version: string): boolean {
  try {
    return window.localStorage.getItem(key(version)) === "1";
  } catch {
    return false;
  }
}

export function skipUpdate(version: string): void {
  try {
    window.localStorage.setItem(key(version), "1");
  } catch {
    // When storage is unavailable, UpdateNotice still postpones it for the current session.
  }
}
