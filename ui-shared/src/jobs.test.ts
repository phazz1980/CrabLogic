import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { onJob, upload, type JobEvent } from "./api";

describe("mock jobs", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("upload emits running steps and then one ok, through the job callback", async () => {
    const seen: JobEvent[] = [];
    const stop = onJob((ev) => seen.push(ev));

    await upload(null, false);
    expect(seen).toEqual([]); // work runs in the background

    await vi.advanceTimersByTimeAsync(2500);
    stop();

    expect(seen.map((e) => e.state)).toEqual(["running", "running", "running", "ok"]);
    expect(seen.every((e) => e.kind === "upload")).toBe(true);
    expect(seen.slice(0, 3).map((e) => [e.phase, e.percent])).toEqual([
      ["check", null], ["kernel", 45], ["modules", 75],
    ]);
    expect(seen[seen.length - 1].text).toContain("готово");
  });

  it("a second job while one runs is refused", async () => {
    const stop = onJob(() => {});
    await upload("COM5", true);
    await expect(upload(null, false)).rejects.toThrow("Уже идёт заливка");
    await vi.advanceTimersByTimeAsync(2500);
    stop();
  });

  it("unsubscribed callbacks get no more events", async () => {
    const seen: JobEvent[] = [];
    const stop = onJob((ev) => seen.push(ev));
    stop();
    await upload(null, false);
    await vi.advanceTimersByTimeAsync(2500);
    expect(seen).toEqual([]);
  });
});
