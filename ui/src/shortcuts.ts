export type AppShortcut =
  | "check"
  | "upload"
  | "forceMaster"
  | "fullscreen"
  | "save"
  | "saveAs"
  | "new"
  | "open"
  | "pinLeft"
  | "pinRight"
  | "undo"
  | "redo"
  | "journal";

const NON_TEXT_INPUT_TYPES = new Set([
  "checkbox",
  "radio",
  "button",
  "submit",
  "reset",
  "range",
  "color",
  "file",
  "image",
]);

interface KeyTargetLike {
  tagName?: unknown;
  type?: unknown;
  isContentEditable?: unknown;
}

export interface ShortcutEventLike {
  key: string;
  code?: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  target: EventTarget | KeyTargetLike | null;
}

/** Whether `target` is an editable text field where native text undo/redo should stay active. */
export function isTextInput(target: EventTarget | KeyTargetLike | null): boolean {
  if (!target || typeof target !== "object") return false;
  const el = target as KeyTargetLike;
  if (el.isContentEditable === true) return true;
  if (typeof el.tagName !== "string") return false;
  const tag = el.tagName.toUpperCase();
  if (tag === "TEXTAREA") return true;
  if (tag !== "INPUT") return false;
  const type = typeof el.type === "string" ? el.type.toLowerCase() : "text";
  return !NON_TEXT_INPUT_TYPES.has(type);
}

/**
 * Matches global application keyboard shortcuts.
 * Uses physical `code` so Ctrl shortcuts keep working regardless of the active keyboard layout (e.g. Russian).
 */
export function matchAppShortcut(e: ShortcutEventLike): AppShortcut | null {
  if (e.key === "F7" && !e.ctrlKey && !e.metaKey && !e.altKey) {
    return "check";
  }
  if (e.key === "F5" && (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey) {
    return "forceMaster";
  }
  if (e.key === "F5" && !e.ctrlKey && !e.metaKey && !e.altKey) {
    return "upload";
  }
  if (e.key === "F11" && !e.ctrlKey && !e.metaKey && !e.altKey) {
    return "fullscreen";
  }
  if (!(e.ctrlKey || e.metaKey) || e.altKey) return null;

  const code = e.code ?? "";
  const key = e.key.toLowerCase();
  const is = (expectedCode: string, expectedKey: string) =>
    code ? code === expectedCode : key === expectedKey;

  if (e.key === "F9" && e.shiftKey) return "journal";
  if (is("KeyS", "s") && e.shiftKey) return "saveAs";
  if (is("KeyS", "s")) return "save";
  if (is("KeyN", "n")) return "new";
  if (is("KeyO", "o")) return "open";
  if (is("KeyL", "l") && e.shiftKey) return "pinLeft";
  if (is("KeyR", "r") && e.shiftKey) return "pinRight";

  if (is("KeyZ", "z") && !e.shiftKey) {
    return isTextInput(e.target) ? null : "undo";
  }
  if (is("KeyY", "y") || (is("KeyZ", "z") && e.shiftKey)) {
    return isTextInput(e.target) ? null : "redo";
  }
  return null;
}
