import { describe, expect, it } from "vitest";
import { isTextInput, matchAppShortcut, type ShortcutEventLike } from "@/shortcuts";

function keyEvent(overrides: Partial<ShortcutEventLike> = {}): ShortcutEventLike {
  return {
    key: "",
    code: "",
    ctrlKey: true,
    metaKey: false,
    altKey: false,
    shiftKey: false,
    target: null,
    ...overrides,
  };
}

describe("isTextInput", () => {
  it("detects text inputs, textareas, and contenteditable elements", () => {
    expect(isTextInput({ tagName: "INPUT", type: "text" })).toBe(true);
    expect(isTextInput({ tagName: "INPUT" })).toBe(true);
    expect(isTextInput({ tagName: "TEXTAREA" })).toBe(true);
    expect(isTextInput({ isContentEditable: true })).toBe(true);
  });

  it("excludes non-text inputs such as checkboxes and select elements", () => {
    expect(isTextInput({ tagName: "INPUT", type: "checkbox" })).toBe(false);
    expect(isTextInput({ tagName: "INPUT", type: "radio" })).toBe(false);
    expect(isTextInput({ tagName: "INPUT", type: "range" })).toBe(false);
    expect(isTextInput({ tagName: "SELECT" })).toBe(false);
    expect(isTextInput(null)).toBe(false);
  });
});

describe("matchAppShortcut", () => {
  it("matches Ctrl+Z on both English and Russian keyboard layouts", () => {
    expect(matchAppShortcut(keyEvent({ key: "z", code: "KeyZ" }))).toBe("undo");
    expect(matchAppShortcut(keyEvent({ key: "я", code: "KeyZ" }))).toBe("undo");
    expect(matchAppShortcut(keyEvent({ key: "Я", code: "KeyZ" }))).toBe("undo");
    expect(matchAppShortcut(keyEvent({ key: "z", metaKey: true, ctrlKey: false, code: "KeyZ" }))).toBe("undo");
  });

  it("matches Ctrl+Y and Ctrl+Shift+Z for redo on both English and Russian layouts", () => {
    expect(matchAppShortcut(keyEvent({ key: "y", code: "KeyY" }))).toBe("redo");
    expect(matchAppShortcut(keyEvent({ key: "н", code: "KeyY" }))).toBe("redo");
    expect(matchAppShortcut(keyEvent({ key: "Z", code: "KeyZ", shiftKey: true }))).toBe("redo");
    expect(matchAppShortcut(keyEvent({ key: "Я", code: "KeyZ", shiftKey: true }))).toBe("redo");
  });

  it("matches save, new, open, and panel pinning shortcuts regardless of layout", () => {
    expect(matchAppShortcut(keyEvent({ key: "ы", code: "KeyS" }))).toBe("save");
    expect(matchAppShortcut(keyEvent({ key: "Ы", code: "KeyS", shiftKey: true }))).toBe("saveAs");
    expect(matchAppShortcut(keyEvent({ key: "т", code: "KeyN" }))).toBe("new");
    expect(matchAppShortcut(keyEvent({ key: "щ", code: "KeyO" }))).toBe("open");
    expect(matchAppShortcut(keyEvent({ key: "Д", code: "KeyL", shiftKey: true }))).toBe("pinLeft");
    expect(matchAppShortcut(keyEvent({ key: "К", code: "KeyR", shiftKey: true }))).toBe("pinRight");
    expect(matchAppShortcut(keyEvent({ key: "F7", code: "F7", ctrlKey: false }))).toBe("check");
  });

  it("preserves native text undo in text fields, while allowing undo on checkboxes and selects", () => {
    expect(
      matchAppShortcut(keyEvent({ key: "z", code: "KeyZ", target: { tagName: "INPUT", type: "text" } })),
    ).toBeNull();
    expect(
      matchAppShortcut(keyEvent({ key: "я", code: "KeyZ", target: { tagName: "TEXTAREA" } })),
    ).toBeNull();
    expect(
      matchAppShortcut(keyEvent({ key: "z", code: "KeyZ", target: { isContentEditable: true } })),
    ).toBeNull();
    expect(
      matchAppShortcut(keyEvent({ key: "z", code: "KeyZ", target: { tagName: "INPUT", type: "checkbox" } })),
    ).toBe("undo");
    expect(
      matchAppShortcut(keyEvent({ key: "z", code: "KeyZ", target: { tagName: "SELECT" } })),
    ).toBe("undo");
  });

  it("opens the hidden diagnostic window only with the journal shortcut", () => {
    expect(matchAppShortcut(keyEvent({ key: "F9", code: "F9", shiftKey: true }))).toBe("journal");
    expect(matchAppShortcut(keyEvent({ key: "F9", code: "F9" }))).toBeNull();
    expect(matchAppShortcut(keyEvent({ key: "F9", code: "F9", shiftKey: true, altKey: true }))).toBeNull();
  });

  it("uses Ctrl+F5 for explicit forced kernel update, not normal F5", () => {
    expect(matchAppShortcut(keyEvent({ key: "F5", code: "F5" }))).toBe("forceMaster");
    expect(matchAppShortcut(keyEvent({ key: "F5", code: "F5", ctrlKey: false }))).toBe("upload");
    expect(matchAppShortcut(keyEvent({ key: "F5", code: "F5", altKey: true }))).toBeNull();
  });

  it("ignores AltGr combinations", () => {
    expect(matchAppShortcut(keyEvent({ key: "z", code: "KeyZ", altKey: true }))).toBeNull();
  });
});
