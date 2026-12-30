import { describe, expect, it } from "vitest";
import { mqttTarget } from "./FindBoardPanel";
import { linkOf } from "./PortPicker";
import type { FoundMqttBoard } from "@crab/shared/api";

const result = (verified: boolean, capabilities: string, id = "c6-012345abcdef"): FoundMqttBoard => ({
  verified, board: { id, name: "synthetic", chip: "esp32c6", version: "2.5.12", build_id: "test", capabilities },
});
describe("protected MQTT target selection", () => {
  it("preserves the selected board identifier through the editor network link", () => {
    const target = mqttTarget(result(true, "discovery,mqtt_ota1"));
    expect(target).toBe("mqtt:c6-012345abcdef");
    expect(linkOf(`tcp:${target}`)).toBe("tcp:mqtt:c6-012345abcdef");
  });
  it("rejects unknown signers, old firmware, invalid identifiers and lookalike capabilities", () => {
    expect(mqttTarget(result(false, "mqtt_ota1"))).toBeNull();
    expect(mqttTarget(result(true, "discovery"))).toBeNull();
    expect(mqttTarget(result(true, "mqtt_ota10"))).toBeNull();
    expect(mqttTarget(result(true, "mqtt_ota1", "../../other"))).toBeNull();
  });
});
