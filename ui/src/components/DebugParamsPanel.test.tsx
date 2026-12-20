import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import type { DebugParam } from "@crab/shared/api";
import { DebugParamRow, parseDebugParam } from "./DebugParamsPanel";
import { BlockDialog } from "@/logic/BlockDialog";

const param: DebugParam = {
  name: "preset", label: "Уставка", kind: "int", min: -10, max: 20, value: 3, default_value: 2, overridden: true,
};

it("validates runtime numeric and logical inputs before submitting", () => {
  expect(parseDebugParam(param, "20")).toBe(20);
  expect(parseDebugParam({ ...param, kind: "float" }, "3,25")).toBe(3.25);
  expect(parseDebugParam({ ...param, kind: "bool" }, false)).toBe(false);
  for (const invalid of ["", "21", "-11", "1.5", "0x10", "Infinity"]) {
    expect(() => parseDebugParam(param, invalid)).toThrow();
  }
});

it("shows effective and original values and disables writes during acknowledgement", () => {
  const html = renderToStaticMarkup(<DebugParamRow param={param} busy onApply={() => {}} />);
  expect(html).toContain("Уставка");
  expect(html).toContain("Сейчас:");
  expect(html).toContain("Исходное:");
  expect(html).toMatch(/<button[^>]*type="submit"[^>]*disabled/);
  expect(html).toMatch(/<button[^>]*type="button"[^>]*disabled/);
});

it("uses the standard block dialog without project edits in debug mode", () => {
  const html = renderToStaticMarkup(<BlockDialog debug write={async () => { throw new Error(); }} blockId="timer" revision={0} onEdited={async () => {}} onError={() => {}} onRenamed={() => {}} onClose={() => {}} />);
  expect(html).toContain('role="dialog"');
  expect(html).toContain("Свойства блока timer");
  expect(html).not.toContain("Сохранить");
  expect(html.match(/role="dialog"/g)).toHaveLength(1);
  expect(html).toContain("Проект не меняется");
});

it("uses whole milliseconds and displays duration units and bounds", () => {
  const duration: DebugParam = { ...param, label: "Задержка", kind: "duration", min: 0, max: 20 };
  expect(parseDebugParam(duration, "0")).toBe(0);
  expect(parseDebugParam(duration, "20")).toBe(20);
  for (const invalid of ["-1", "0,5", "21"]) {
    expect(() => parseDebugParam(duration, invalid)).toThrow();
  }
  expect(() => parseDebugParam({ ...duration, min: null }, "-1")).toThrow();
  const html = renderToStaticMarkup(<DebugParamRow param={duration} busy={false} onApply={() => {}} />);
  expect(html).toContain("Задержка, мс");
  expect(html).toContain("Мин.");
  expect(html).toContain("Макс.");
  expect(html).toContain('inputMode="numeric"');
});
