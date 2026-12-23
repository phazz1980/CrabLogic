import { X } from "lucide-react";
import * as api from "@crab/shared/api";
import type { DiagInfo } from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

export interface DiagnosticsWindowProps {
  /** The latest figures of the board; null while it has not told (no link, a master without them). */
  diag: DiagInfo | null;
  onClose: () => void;
  onError: (e: unknown) => void;
}

const TH = "px-2 py-0.5 text-left text-[11px] font-medium text-muted-foreground";
const TD = "px-2 py-0.5 text-xs";

/** A floating window with the cycle and memory figures of the board (the egui «Диагностика»). */
export function DiagnosticsWindow({ diag, onClose, onError }: DiagnosticsWindowProps) {
  return (
    <div
      role="dialog"
      aria-label="Диагностика"
      className="fixed right-3 bottom-10 z-40 flex max-h-[70vh] w-[400px] flex-col rounded-md border bg-card text-card-foreground shadow-lg"
    >
      <div className="flex items-center justify-between border-b px-3 py-1.5">
        <span className="text-xs font-medium">Диагностика</span>
        <Button variant="ghost" size="icon" className="size-5" data-debug-panel-nav aria-label="Закрыть" onClick={onClose}>
          <X className="size-3.5" />
        </Button>
      </div>
      <div className="min-h-0 flex-1 overflow-auto p-2">
        <table className="w-full">
          <tbody>
            <tr>
              <td className={TD}>Версия мастера</td>
              <td className={cn(TD, "text-right font-mono")}>{diag?.master_version ?? "—"}</td>
            </tr>
            {diag?.baud_rate != null && (
              <tr>
                <td className={TD}>Скорость UART</td>
                <td className={cn(TD, "text-right font-mono")}>{diag.baud_rate} бод</td>
              </tr>
            )}
            <tr title={diag?.uptime
              ? "Время с последнего запуска микроконтроллера, не с подключения отладки"
              : "Плата ещё не сообщила время работы. Старые мастер-прошивки не передают его по кабелю."}>
              <td className={TD}>Время работы платы</td>
              <td className={cn(TD, "text-right font-mono")}>{diag?.uptime ?? "—"}</td>
            </tr>
          </tbody>
        </table>
        {!diag ? (
          <p className="px-2 py-0.5 text-xs text-muted-foreground">
            Нет данных: плата не на связи или прошивка без диагностики
          </p>
        ) : diag.rows.length === 0 && diag.sheets.length === 0 && diag.modules.length === 0 && diag.stacks.length === 0 ? (
          <p className="px-2 py-0.5 text-xs text-muted-foreground">Пока нет данных о цикле и памяти.</p>
        ) : (
          <>
            <table className="w-full">
              <tbody>
                {diag.rows.map((r) => (
                  <tr key={r.label} className="odd:bg-accent/40" title={r.hint ?? undefined}>
                    <td className={TD}>{r.label}</td>
                    <td className={cn(TD, "text-right font-mono", r.warn && "text-(--md-warning)")}>{r.value}</td>
                  </tr>
                ))}
              </tbody>
            </table>
            {diag.sheets.length > 0 && (
              <table className="mt-2 w-full border-t pt-1">
                <thead>
                  <tr>
                    <th className={TH}>Лист</th>
                    <th className={cn(TH, "text-right")}>Последний</th>
                    <th className={cn(TH, "text-right")}>Макс</th>
                  </tr>
                </thead>
                <tbody>
                  {diag.sheets.map((s) => (
                    <tr key={s.sheet} className="odd:bg-accent/40">
                      <td className={TD}>Лист {s.sheet}</td>
                      <td className={cn(TD, "text-right font-mono")}>{s.last}</td>
                      <td className={cn(TD, "text-right font-mono")}>{s.max}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
            {diag.modules.length > 0 && (
              <table className="mt-2 w-full border-t pt-1">
                <thead>
                  <tr>
                    <th className={TH}>Модуль</th>
                    <th className={cn(TH, "text-right")} title="Память WASM модуля (строки и буферы)">
                      Память, КБ
                    </th>
                    <th className={cn(TH, "text-right")}>Код, КБ</th>
                    <th className={cn(TH, "text-right")}>Файл, КБ</th>
                    {diag.modules.some((m) => m.mode) && (
                      <th
                        className={TH}
                        title="Ускорен: лист заранее скомпилирован в код процессора (AOT). Без ускорения: лист выполняет интерпретатор, медленнее"
                      >
                        Режим
                      </th>
                    )}
                  </tr>
                </thead>
                <tbody>
                  {diag.modules.map((m) => (
                    <tr key={m.name} className="odd:bg-accent/40">
                      <td className={TD}>{m.name}</td>
                      <td className={cn(TD, "text-right font-mono")}>{m.mem}</td>
                      <td className={cn(TD, "text-right font-mono")}>{m.code}</td>
                      <td className={cn(TD, "text-right font-mono")}>{m.wasm}</td>
                      {m.mode !== null && <td className={TD}>{m.mode}</td>}
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
            {diag.stacks.length > 0 && (
              <table className="mt-2 w-full border-t pt-1">
                <thead>
                  <tr>
                    <th className={TH}>Задача</th>
                    <th className={cn(TH, "text-right")} title="Сколько стека задачи ни разу не использовалось с запуска">
                      Стек не тронут, байт
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {diag.stacks.map((s) => (
                    <tr key={s.task} className="odd:bg-accent/40">
                      <td className={TD}>{s.task}</td>
                      <td className={cn(TD, "text-right font-mono", s.warn && "text-(--md-warning)")}>{s.left}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
            <div className="mt-2 border-t pt-2">
              <Button
                variant="outline"
                size="sm"
                className="h-6 px-2 text-xs"
                title="Начать фиксацию максимального времени заново"
                onClick={() => api.debugResetStats().catch(onError)}
              >
                Сбросить максимумы
              </Button>
            </div>
          </>
        )}
      </div>
    </div>
  );
}
