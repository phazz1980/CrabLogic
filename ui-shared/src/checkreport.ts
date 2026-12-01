// Model of the check and build results shown in the bottom panel «Проверка».

import type { CheckItem, CheckResult } from "./api";

/** One report: the result of «Проверить» or «Собрать» (a build error is one error row). */
export interface CheckReport {
  title: string;
  errors: CheckItem[];
  warnings: CheckItem[];
}

export interface ReportRow {
  kind: "error" | "warning";
  item: CheckItem;
}

export function reportFromCheck(result: CheckResult): CheckReport {
  return { title: "Проверка", errors: result.errors, warnings: result.warnings };
}

/** A failed build: its error text becomes one error row without a block. */
export function reportFromBuildError(text: string): CheckReport {
  return { title: "Сборка", errors: [{ text }], warnings: [] };
}

/** Rows in the order of the panel: all errors, then all warnings. */
export function reportRows(report: CheckReport): ReportRow[] {
  return [
    ...report.errors.map((item) => ({ kind: "error" as const, item })),
    ...report.warnings.map((item) => ({ kind: "warning" as const, item })),
  ];
}

/** Short text of the result, as the egui editor writes it to the log. */
export function reportSummary(report: CheckReport): string {
  const errors = report.errors.length;
  const warnings = report.warnings.length;
  const head = errors === 0 ? `${report.title}: ошибок нет` : `${report.title}: ошибок — ${errors}`;
  return warnings === 0 ? head : `${head}, предупреждений — ${warnings}`;
}
