import { useState } from "react";
import { X } from "lucide-react";
import * as api from "@crab/shared/api";
import type { DebugText, DebugValue } from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

export interface ValuesWindowProps {
  values: DebugValue[];
  texts: DebugText[];
  /** The board is on the line with the schema (else there is nothing to show). */
  online: boolean;
  onClose: () => void;
  onError: (e: unknown) => void;
}

const TD = "px-2 py-0.5 text-xs";

/** Text of a live value: «—» when the board has not told it, a number or да/нет. */
export function valueText(v: DebugValue): string {
  if (v.value === null || v.value === undefined) return "—";
  if (v.ty === "bool") return v.value ? "1" : "0";
  return String(v.value);
}

/** What the number field holds → the value to send; null when it is not a number. */
export function parseNumber(text: string, ty: string): number | null {
  const x = Number(text.trim().replace(",", "."));
  if (text.trim() === "" || !Number.isFinite(x)) return null;
  return ty === "int" ? Math.round(x) : x;
}

function Row({ v, onError }: { v: DebugValue; onError: (e: unknown) => void }) {
  const [text, setText] = useState("");
  const send = (mode: "set" | "force" | "release", value?: boolean | number) =>
    api.debugSetValue(v.index, mode, value).catch(onError);
  const number = parseNumber(text, v.ty);
  const on = v.value === true;
  return (
    <tr className="odd:bg-accent/40">
      <td className={TD}>{v.label}</td>
      <td
        className={cn(TD, "font-mono", v.forced && "bg-[#ffb74d] font-bold text-[#301700]")}
        title={v.forced ? "ПКМ — снять форсировку этого значения" : undefined}
        onContextMenu={v.forced ? (e) => {
          e.preventDefault();
          e.stopPropagation();
          send("release");
        } : undefined}
      >
        {valueText(v)}
        {v.forced ? " F" : ""}
      </td>
      <td className={cn(TD, "whitespace-nowrap")}>
        {v.ty === "bool" && (
          <span className="flex gap-1">
            {v.can_set && (
              <Button variant="outline" size="sm" className="h-5 px-1.5 text-[11px]" title="Переключить переменную один раз" onClick={() => send("set", !on)}>
                {on ? "Записать 0" : "Записать 1"}
              </Button>
            )}
            {[true, false].map((b) => (
              <Button
                key={String(b)}
                variant="outline"
                size="sm"
                className={cn("h-5 px-1.5 text-[11px]", v.forced && v.value === b && "bg-accent")}
                onClick={() => send("force", b)}
              >
                Форс. {b ? 1 : 0}
              </Button>
            ))}
            {v.forced && (
              <Button variant="ghost" size="sm" className="h-5 px-1.5 text-[11px]" title="Снять форсировку" onClick={() => send("release")}>
                Снять
              </Button>
            )}
          </span>
        )}
        {(v.ty === "int" || v.ty === "float") && (
          <span className="flex gap-1">
            <input
              className="h-5 w-16 rounded border bg-background px-1 font-mono text-[11px]"
              value={text}
              placeholder={valueText(v)}
              aria-label={`Значение ${v.label}`}
              onChange={(e) => setText(e.target.value)}
            />
            {v.can_set && (
              <Button variant="outline" size="sm" className="h-5 px-1.5 text-[11px]" disabled={number === null} onClick={() => number !== null && send("set", number)}>
                Записать
              </Button>
            )}
            <Button variant="outline" size="sm" className="h-5 px-1.5 text-[11px]" disabled={number === null} onClick={() => number !== null && send("force", number)}>
              Форс.
            </Button>
            {v.forced && (
              <Button variant="ghost" size="sm" className="h-5 px-1.5 text-[11px]" title="Снять форсировку" onClick={() => send("release")}>
                Снять
              </Button>
            )}
          </span>
        )}
      </td>
    </tr>
  );
}

function Group({ title, rows, onError }: { title: string; rows: DebugValue[]; onError: (e: unknown) => void }) {
  return (
    <div className="mb-2">
      <div className="px-2 py-0.5 text-xs font-medium">{title}</div>
      {rows.length === 0 ? (
        <div className="px-2 py-0.5 text-xs text-muted-foreground">нет</div>
      ) : (
        <table className="w-full">
          <tbody>
            {rows.map((v) => (
              <Row key={v.index} v={v} onError={onError} />
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}

/** A floating window with the inputs, variables, arrays and strings of the board (the egui «Входы и переменные»). */
export function ValuesWindow({ values, texts, online, onClose, onError }: ValuesWindowProps) {
  const arrays = new Map<string, DebugValue[]>();
  for (const v of values) {
    if (v.group.startsWith("array:")) {
      const name = v.group.slice("array:".length);
      arrays.set(name, [...(arrays.get(name) ?? []), v]);
    }
  }
  return (
    <div
      role="dialog"
      aria-label="Входы и переменные"
      className="fixed bottom-10 left-16 z-40 flex max-h-[70vh] w-[480px] flex-col rounded-md border bg-card text-card-foreground shadow-lg"
    >
      <div className="flex items-center justify-between border-b px-3 py-1.5">
        <span className="text-xs font-medium">Входы и переменные</span>
        <Button variant="ghost" size="icon" className="size-5" data-debug-panel-nav aria-label="Закрыть" onClick={onClose}>
          <X className="size-3.5" />
        </Button>
      </div>
      <div className="min-h-0 flex-1 overflow-auto p-2">
        {!online ? (
          <p className="px-2 py-0.5 text-xs text-muted-foreground">
            Нет данных: плата не на связи или прошивка для другой схемы
          </p>
        ) : (
          <>
            <Group title="Входы" rows={values.filter((v) => v.group === "inputs")} onError={onError} />
            <Group title="Переменные" rows={values.filter((v) => v.group === "vars")} onError={onError} />
            {[...arrays].map(([name, rows]) => (
              <Group key={name} title={`${name} [${rows.length}]`} rows={rows} onError={onError} />
            ))}
            {texts.length > 0 && (
              <div className="mb-2">
                <div className="px-2 py-0.5 text-xs font-medium">Строки</div>
                <table className="w-full">
                  <tbody>
                    {texts.map((t) => (
                      <tr key={t.label} className="odd:bg-accent/40">
                        <td className={TD}>{t.label}</td>
                        <td className={cn(TD, "font-mono")}>{t.value === null ? "—" : JSON.stringify(t.value)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
            <p className="border-t px-2 pt-2 text-[11px] text-muted-foreground">
              Разовая запись в отладке платы недоступна. «Форс.» держит значение, пока
              форсировку не снимут; форсированный вход не зависит от сигнала на выводе платы.
            </p>
          </>
        )}
      </div>
    </div>
  );
}
