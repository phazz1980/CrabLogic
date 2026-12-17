import { describe, expect, it } from "vitest";
import { decodeZigbeeError } from "./zigbeeError";

describe("decodeZigbeeError", () => {
  it("returns null for zero and non-integers", () => {
    expect(decodeZigbeeError(0)).toBeNull();
    expect(decodeZigbeeError(1.5)).toBeNull();
    expect(decodeZigbeeError(Number.NaN)).toBeNull();
  });

  it("decodes known ESP-IDF Zigbee error codes", () => {
    expect(decodeZigbeeError(-1)).toEqual({
      short: "сбой сети",
      detail: expect.stringContaining("ESP_FAIL"),
    });
    expect(decodeZigbeeError(257)).toEqual({
      short: "нет памяти",
      detail: expect.stringContaining("0x101"),
    });
    expect(decodeZigbeeError(261)).toEqual({
      short: "нет разделов ZB",
      detail: expect.stringContaining("zb_storage/zb_fct"),
    });
    expect(decodeZigbeeError(263)).toEqual({
      short: "таймаут",
      detail: expect.stringContaining("0x107"),
    });
  });

  it("formats unknown non-zero codes in hex", () => {
    expect(decodeZigbeeError(0x3001)).toEqual({
      short: "0x3001",
      detail: "12289 (0x3001) — код ошибки Espressif",
    });
  });
});
