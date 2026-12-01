import { describe, expect, it } from "vitest";
import { checkProject } from "./api";
import { reportFromBuildError, reportFromCheck, reportRows, reportSummary } from "./checkreport";

describe("check report", () => {
  it("mock check gives panel rows: the error first, with its block, then the warning", async () => {
    const report = reportFromCheck(await checkProject());
    const rows = reportRows(report);
    expect(rows.map((r) => r.kind)).toEqual(["error", "warning"]);
    expect(rows[0].item.block).toBe("low");
    expect(rows[1].item.block).toBeUndefined();
    expect(reportSummary(report)).toBe("Проверка: ошибок — 1, предупреждений — 1");
  });

  it("a build error becomes one error row without a block", () => {
    const report = reportFromBuildError("лист 2: нет порта");
    expect(reportRows(report)).toEqual([{ kind: "error", item: { text: "лист 2: нет порта" } }]);
    expect(reportSummary(report)).toBe("Сборка: ошибок — 1");
  });

  it("an empty check says there are no errors", () => {
    expect(reportSummary(reportFromCheck({ errors: [], warnings: [] }))).toBe("Проверка: ошибок нет");
  });
});
