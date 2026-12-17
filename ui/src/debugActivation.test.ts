import { describe, expect, it, vi } from "vitest";
import type { DebugFrame } from "@crab/shared/api";
import { runDebugActivation } from "./debugActivation";

const match: DebugFrame = {
  connected: true, online: true, status: "connected", needs_password: false, stale: false,
  diag: null, values: [], texts: [], forced: 0, address: null, ports: {},
};
const mismatch = { ...match, online: false, stale: true };
const idle = { force: false, connected: false, simulating: false };

function scenario(frame = match, accepted = true) {
  const calls: string[] = [];
  const effects = {
    confirm: vi.fn((_message: string) => { calls.push("confirm"); return accepted; }),
    connect: vi.fn(async (_target: string | null) => { calls.push("connect"); return frame; }),
    disconnect: vi.fn(async () => { calls.push("disconnect"); }),
    stopSimulation: vi.fn(async () => { calls.push("stopSimulation"); }),
    upload: vi.fn(async (_target: string | null, _debug: boolean) => { calls.push("upload"); }),
    applyFrame: vi.fn((_frame: DebugFrame) => { calls.push("applyFrame"); }),
    showInfo: vi.fn((_message: string) => {}),
  };
  return { calls, effects };
}

describe("chain button debug activation", () => {
  it("attaches to a matching board without uploading", async () => {
    const { calls, effects } = scenario();
    await runDebugActivation("COM9", idle, effects);
    expect(calls).toEqual(["connect", "applyFrame"]);
    expect(effects.connect).toHaveBeenCalledWith("COM9");
  });

  it("uploads the current schema with debug after a confirmed mismatch", async () => {
    const { calls, effects } = scenario(mismatch);
    await runDebugActivation("tcp:board", idle, effects);
    expect(calls).toEqual(["connect", "disconnect", "confirm", "upload"]);
    expect(effects.upload).toHaveBeenCalledWith("tcp:board", true);
  });

  it("only closes the temporary probe when a mismatch upload is declined", async () => {
    const { calls, effects } = scenario(mismatch, false);
    await runDebugActivation(null, idle, effects);
    expect(calls).toEqual(["connect", "disconnect", "confirm"]);
    expect(effects.upload).not.toHaveBeenCalled();
  });

  it("forces a fresh debug upload without probing, even on an already matching active link", async () => {
    const { calls, effects } = scenario();
    await runDebugActivation("COM9", { ...idle, force: true, connected: true }, effects);
    expect(calls).toEqual(["confirm", "upload"]);
    expect(effects.upload).toHaveBeenCalledWith("COM9", true);
  });

  it("keeps the active debug session or simulation unchanged when forced upload is declined", async () => {
    for (const active of [{ connected: true, simulating: false }, { connected: false, simulating: true }]) {
      const { calls, effects } = scenario(match, false);
      await runDebugActivation(null, { force: true, ...active }, effects);
      expect(calls).toEqual(["confirm"]);
      expect(effects.disconnect).not.toHaveBeenCalled();
      expect(effects.stopSimulation).not.toHaveBeenCalled();
    }
  });

  it("only stops simulation after confirming the forced upload", async () => {
    const { calls, effects } = scenario();
    await runDebugActivation(null, { ...idle, force: true, simulating: true }, effects);
    expect(calls).toEqual(["confirm", "stopSimulation", "upload"]);
    expect(effects.upload).toHaveBeenCalledWith(null, true);
  });

  it("asks before manually disconnecting from debug", async () => {
    const accepted = scenario();
    const denied = scenario(match, false);
    await runDebugActivation(null, { ...idle, connected: true }, accepted.effects);
    await runDebugActivation(null, { ...idle, connected: true }, denied.effects);
    expect(accepted.calls).toEqual(["confirm", "disconnect"]);
    expect(denied.calls).toEqual(["confirm"]);
  });

  it("asks before closing simulation to try a normal connection", async () => {
    const accepted = scenario();
    const denied = scenario(match, false);
    await runDebugActivation(null, { ...idle, simulating: true }, accepted.effects);
    await runDebugActivation(null, { ...idle, simulating: true }, denied.effects);
    expect(accepted.calls).toEqual(["confirm", "stopSimulation", "connect", "applyFrame"]);
    expect(denied.calls).toEqual(["confirm"]);
  });
});
