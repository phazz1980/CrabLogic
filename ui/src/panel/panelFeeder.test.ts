import { describe, expect, it } from "vitest";
import {
  feederOptions,
  feederValue,
  NOT_CONNECTED,
  designationLabel,
  reconnectFeederArgs,
  type FeederDeviceLike,
} from "@/panel/panelFeeder";

const sampleDevices: FeederDeviceLike[] = [
  { id: "X1", kind: "feed", load: "Q2.1", from: "" },
  { id: "Q2.1", kind: "breaker", load: "Q2.2", from: "" },
  { id: "Q2.2", kind: "breaker", load: "", from: "" },
  { id: "Q2.3", kind: "breaker", load: "", from: "", free: true },
  { id: "M1", kind: "motor", load: "", from: "Q2.1" },
];

describe("panelFeeder", () => {
  it("resolves feederValue for feed-connected, device-connected, and disconnected devices", () => {
    expect(feederValue(sampleDevices, sampleDevices[1])).toBe("X1");
    expect(feederValue(sampleDevices, sampleDevices[2])).toBe("Q2.1");
    expect(feederValue(sampleDevices, sampleDevices[4])).toBe("Q2.1");
    expect(feederValue(sampleDevices, sampleDevices[3])).toBe(NOT_CONNECTED);
    expect(feederValue(sampleDevices, { id: "Q2.4", kind: "breaker", load: "", from: "" })).toBe("");
  });

  it("includes Отключен in feederOptions alongside feedable devices (excluding self and motors)", () => {
    const opts = feederOptions(sampleDevices, sampleDevices[2]);
    expect(opts[0]).toEqual({ value: NOT_CONNECTED, label: "Отключен" });
    expect(opts.map((o) => o.value)).toEqual([NOT_CONNECTED, "X1", "Q2.1", "Q2.3"]);
    expect(opts.map((o) => o.value)).not.toContain("Q2.2");
    expect(opts.map((o) => o.value)).not.toContain("M1");
  });

  it("shows the comment next to the designation in the feeder list", () => {
    const devices: FeederDeviceLike[] = [
      { id: "Q2.1", kind: "breaker", load: "", from: "", comment: "насос подпитки" },
      { id: "Q2.2", kind: "breaker", load: "", from: "" },
    ];
    const opts = feederOptions(devices, { id: "M1", kind: "motor", load: "", from: "" });
    expect(opts.map((o) => o.label)).toEqual(["Отключен", "−Q2.1 — насос подпитки", "−Q2.2"]);
    expect(designationLabel({ id: "Q2.2" })).toBe("−Q2.2");
  });

  it("builds reconnect_panel_device args for disconnected, feed, and upstream device", () => {
    expect(reconnectFeederArgs("Q2.3", NOT_CONNECTED)).toEqual({ id: "Q2.3", disconnected: true });
    expect(reconnectFeederArgs("Q2.3", "")).toEqual({ id: "Q2.3", fed_by: null });
    expect(reconnectFeederArgs("Q2.3", "Q2.1")).toEqual({ id: "Q2.3", fed_by: "Q2.1" });
  });
});
