import { describe, expect, it } from "vitest";
import { initialPanelState, panelReducer, type PanelState } from "@/components/panelState";

/** An unpinned, closed panel. */
function unpinned(): PanelState {
  return initialPanelState(false);
}

/** An unpinned panel that is open, with the pointer and focus outside it. */
function openPanel(): PanelState {
  return panelReducer(unpinned(), { type: "request" });
}

describe("panelReducer: opening", () => {
  it("hovering the strip starts the open timer, and the timeout opens the panel", () => {
    const hovered = panelReducer(unpinned(), { type: "hover-enter" });
    expect(hovered.timer).toBe("open");
    expect(hovered.open).toBe(false);

    const opened = panelReducer(hovered, { type: "timeout" });
    expect(opened.open).toBe(true);
    expect(opened.timer).toBe("none");
  });

  it("leaving the strip before the delay cancels the opening", () => {
    const hovered = panelReducer(unpinned(), { type: "hover-enter" });
    const left = panelReducer(hovered, { type: "hover-leave" });
    expect(left.timer).toBe("none");
    expect(left.open).toBe(false);
  });

  it("a click (request) opens at once without a timer", () => {
    const opened = panelReducer(unpinned(), { type: "request" });
    expect(opened.open).toBe(true);
    expect(opened.timer).toBe("none");
  });

  it("a request from another part of the app opens an unpinned panel", () => {
    expect(panelReducer(unpinned(), { type: "request" }).open).toBe(true);
  });

  it("a pinned panel ignores hover and requests", () => {
    const pinned = initialPanelState(true);
    expect(panelReducer(pinned, { type: "hover-enter" }).timer).toBe("none");
    expect(panelReducer(pinned, { type: "request" }).open).toBe(false);
  });
});

describe("panelReducer: closing", () => {
  it("leaving the open panel closes it after the timeout", () => {
    const left = panelReducer(openPanel(), { type: "hover-leave" });
    expect(left.timer).toBe("close");
    expect(left.open).toBe(true);

    const closed = panelReducer(left, { type: "timeout" });
    expect(closed.open).toBe(false);
  });

  it("re-entering the panel before the timeout keeps it open", () => {
    const left = panelReducer(openPanel(), { type: "hover-leave" });
    const back = panelReducer(left, { type: "hover-enter" });
    expect(back.timer).toBe("none");
    expect(panelReducer(back, { type: "timeout" }).open).toBe(true);
  });

  it("leaving while focus is inside does not start the close timer", () => {
    const focused = panelReducer(openPanel(), { type: "focus-in" });
    const left = panelReducer(focused, { type: "hover-leave" });
    expect(left.timer).toBe("none");
    expect(left.open).toBe(true);
  });

  it("losing focus after leaving starts the close timer", () => {
    const focused = panelReducer(openPanel(), { type: "focus-in" });
    const left = panelReducer(focused, { type: "hover-leave" });
    const blurred = panelReducer(left, { type: "focus-out" });
    expect(blurred.timer).toBe("close");
  });

  it("a timeout does not close the panel while focus is inside", () => {
    const focused: PanelState = { ...openPanel(), focusIn: true, timer: "close" };
    expect(panelReducer(focused, { type: "timeout" }).open).toBe(true);
  });

  it("focus coming back cancels a pending close", () => {
    const leaving: PanelState = { ...openPanel(), timer: "close" };
    const back = panelReducer(leaving, { type: "focus-in" });
    expect(back.timer).toBe("none");
    expect(back.open).toBe(true);
  });

  it("Esc closes the overlay", () => {
    expect(panelReducer(openPanel(), { type: "esc" }).open).toBe(false);
  });

  it("a press outside closes the overlay even when focus was inside it", () => {
    const focused = panelReducer(openPanel(), { type: "focus-in" });
    expect(panelReducer(focused, { type: "outside-click" }).open).toBe(false);
  });

  it("Esc and outside clicks do nothing to a pinned panel", () => {
    const pinned = initialPanelState(true);
    expect(panelReducer(pinned, { type: "esc" })).toBe(pinned);
    expect(panelReducer(pinned, { type: "outside-click" })).toBe(pinned);
  });
});

describe("panelReducer: drag", () => {
  it("a drag start closes the open overlay at once", () => {
    const dragged = panelReducer(openPanel(), { type: "drag-start" });
    expect(dragged.open).toBe(false);
    expect(dragged.dragging).toBe(true);
  });

  it("while dragging, hovering does not open the panel", () => {
    const dragged = panelReducer(unpinned(), { type: "drag-start" });
    expect(panelReducer(dragged, { type: "hover-enter" }).timer).toBe("none");
  });

  it("drag end clears the dragging flag", () => {
    const dragged = panelReducer(unpinned(), { type: "drag-start" });
    expect(panelReducer(dragged, { type: "drag-end" }).dragging).toBe(false);
  });

  it("a drag does not close a pinned panel", () => {
    const dragged = panelReducer(initialPanelState(true), { type: "drag-start" });
    expect(dragged.pinned).toBe(true);
    expect(dragged.dragging).toBe(true);
  });
});

describe("panelReducer: pin", () => {
  it("pinning docks the panel and closes the overlay", () => {
    const pinned = panelReducer(openPanel(), { type: "pin" });
    expect(pinned.pinned).toBe(true);
    expect(pinned.open).toBe(false);
    expect(pinned.timer).toBe("none");
  });

  it("unpinning collapses the panel to the strip", () => {
    const unpinnedNow = panelReducer(initialPanelState(true), { type: "unpin" });
    expect(unpinnedNow.pinned).toBe(false);
    expect(unpinnedNow.open).toBe(false);
  });
});
