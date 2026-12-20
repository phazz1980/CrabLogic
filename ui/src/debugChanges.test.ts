import { beforeEach, expect, it, vi } from "vitest";
import * as api from "@crab/shared/api";
import { type Change, projectCommands, readChanges, recordChange, saveChanges, storeChanges } from "./debugChanges";

vi.mock("@crab/shared/api", () => ({
  status: vi.fn(), blockInfo: vi.fn(), runCommands: vi.fn(), saveProject: vi.fn(), undo: vi.fn(),
}));

const project = { path: "D:/A.crab", name: "A" };
const kp: Change = { block: "PID1", blockKind: "pid", name: "kp", label: "Kp", kind: "float", default_value: 1, value: 2.5 };
const ki: Change = { ...kp, name: "ki", default_value: Math.fround(0.1), value: 0.5 };
const timer: Change = { block: "T", blockKind: "timer_on", name: "time", label: "Время", kind: "duration", default_value: 5000, value: 8000 };
const pid = { kind: "pid", params: [{ name: "kp", kind: "float", value: 1 }, { name: "ki", kind: "float", value: 0.1 }] } as api.BlockInfo;
const ton = { kind: "timer_on", params: [{ name: "time", kind: "duration", value: "5s" }] } as api.BlockInfo;
const disconnect = vi.fn(async () => {});

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(api.status).mockResolvedValue(project as api.Status);
  vi.mocked(api.blockInfo).mockImplementation(async block => block === "T" ? ton : pid);
});

it("keeps the latest confirmation, including zero, and removes a reset", () => {
  const rows = recordChange([kp, timer], { ...kp, value: 0 });
  expect(rows).toEqual([timer, { ...kp, value: 0 }]);
  expect(recordChange(rows, { ...kp, value: 1 })).toEqual([timer]);
});

it("recovers a draft after link loss only for its own file and clears it on discard", () => {
  const map = new Map<string, string>();
  const storage = { getItem: map.get.bind(map), setItem: map.set.bind(map), removeItem: map.delete.bind(map) } as unknown as Storage;
  storeChanges(storage, project.path, [timer, kp]);
  expect(readChanges(storage, "D:/B.crab")).toEqual([]);
  expect(readChanges(storage, project.path)).toEqual([timer, kp]);
  storeChanges(storage, project.path, []);
  expect(readChanges(storage, project.path)).toEqual([]);
});

it("groups selected fields in one undo step and converts duration units", async () => {
  await saveChanges([kp, ki, timer], project, disconnect);
  expect(api.runCommands).toHaveBeenCalledExactlyOnceWith([
    { name: "set_params", args: { id: "PID1", params: { kp: 2.5, ki: 0.5 } } },
    { name: "set_params", args: { id: "T", params: { time: "8s" } } },
  ]);
  expect(disconnect).toHaveBeenCalledBefore(vi.mocked(api.runCommands));
  expect(api.saveProject).toHaveBeenCalledOnce();
});

it("only writes selected values, skips matching values and preserves false", () => {
  const flag: Change = { ...kp, block: "S", blockKind: "scale", name: "clamp", kind: "bool", default_value: true, value: false };
  const scale = { kind: "scale", params: [{ name: "clamp", kind: "bool", value: true }] } as api.BlockInfo;
  const blocks = new Map([["PID1", pid], ["S", scale]]);
  expect(projectCommands([ki, flag], blocks).map(c => c.args.params)).toEqual([{ ki: 0.5 }, { clamp: false }]);
  expect(projectCommands([{ ...kp, value: 1 }], blocks)).toEqual([]);
});

it("rejects a changed baseline or input binding before disconnecting", async () => {
  await expect(saveChanges([{ ...kp, default_value: 5 }], project, disconnect)).rejects.toThrow("PID1.kp");
  vi.mocked(api.blockInfo).mockResolvedValue({ ...pid, params: [{ ...pid.params[0], as_input: true }] });
  await expect(saveChanges([kp], project, disconnect)).rejects.toThrow("PID1.kp");
  expect(disconnect).not.toHaveBeenCalled();
  expect(api.runCommands).not.toHaveBeenCalled();
});

it("never writes into a different project", async () => {
  await expect(saveChanges([kp], { ...project, path: "B.crab" }, disconnect)).rejects.toThrow("другой проект");
  expect(api.runCommands).not.toHaveBeenCalled();
  expect(api.saveProject).not.toHaveBeenCalled();
});

it("rolls back the batch on a file conflict and permits retry", async () => {
  vi.mocked(api.saveProject).mockRejectedValueOnce(new Error("conflict"));
  await expect(saveChanges([kp], project, disconnect)).rejects.toThrow("conflict");
  expect(api.undo).toHaveBeenCalledOnce();
  await saveChanges([kp], project, disconnect);
  expect(api.saveProject).toHaveBeenCalledTimes(2);
});
