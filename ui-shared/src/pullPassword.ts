/** True when the board copy is encrypted or a network link needs a password (`pull_project` errors). */
export function needsPassword(error: unknown): boolean {
  const text = String(error);
  return text.includes("--password") || text.includes("нужен пароль");
}

/** True when the password typed for `pull_project` was refused: the dialog stays open. */
export function isWrongPassword(error: unknown): boolean {
  return String(error).includes("неверный пароль");
}
