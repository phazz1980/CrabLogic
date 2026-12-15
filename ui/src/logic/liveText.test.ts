import { expect, it } from "vitest";
import { linkedTextInputs } from "./liveText";

it("shows a live IP at its connected inputs without exposing controls or copying numeric values", () => {
  const result = linkedTextInputs([
    { from: "wifi.ip", to: "var_set.in", ty: "string" },
    { from: "wifi.ip", to: "web_text.in", ty: "string" },
    { from: "wifi.ready", to: "lamp.en", ty: "bool" },
    { from: "missing.out", to: "absent.in", ty: "string" },
  ], {
    "wifi.ip": { value: "192.168.0.12", edit: "text" },
    "wifi.ready": { value: true },
  });
  expect(result.get("var_set")?.in).toEqual({ value: "192.168.0.12" });
  expect(result.get("web_text")?.in).toEqual({ value: "192.168.0.12" });
  expect(result.has("lamp")).toBe(false);
  expect(result.has("absent")).toBe(false);
});
