import { useEffect, useRef, useState, type FormEvent } from "react";
import * as api from "@crab/shared/api";
import type { DebugParam, DebugParams } from "@crab/shared/api";
import { Button } from "@/components/ui/button";

const errorText = (error: unknown): string => error instanceof Error ? error.message : String(error);

export function parseDebugParam(param: DebugParam, input: string | boolean): number | boolean {
  if (param.kind === "bool") {
    if (typeof input === "boolean") return input;
    throw new Error("Выберите логическое значение.");
  }
  const text = typeof input === "string" ? input.trim().replace(",", ".") : "";
  if (!/^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[+-]?\d+)?$/i.test(text)) {
    throw new Error("Введите число.");
  }
  const number = Number(text);
  if (!Number.isFinite(number)) throw new Error("Введите конечное число.");
  if ((param.kind === "int" || param.kind === "duration") && !Number.isSafeInteger(number)) throw new Error("Введите целое число.");
  if (param.kind === "duration" && number < 0) throw new Error("Длительность не может быть отрицательной.");
  if (param.min !== null && number < param.min) throw new Error("Минимум: " + param.min + ".");
  if (param.max !== null && number > param.max) throw new Error("Максимум: " + param.max + ".");
  return number;
}

const draftOf = (v: boolean | number): boolean | string => typeof v === "boolean" ? v : String(v);
const showValue = (v: boolean | number): string => typeof v === "boolean" ? (v ? "Да" : "Нет") : String(v);

export function DebugParamRow({ param, busy, onApply }: {
  param: DebugParam;
  busy: boolean;
  onApply: (value: boolean | number | null) => void;
}) {
  const [draft, setDraft] = useState(() => draftOf(param.value));
  const [error, setError] = useState("");
  useEffect(() => setDraft(draftOf(param.value)), [param.value, param.overridden]);

  function submit(event: FormEvent) {
    event.preventDefault();
    if (busy) return;
    try {
      const value = parseDebugParam(param, draft);
      setError("");
      onApply(value);
    } catch (e) {
      setError(errorText(e));
    }
  }

  return <form onSubmit={submit} className="grid gap-2 rounded border p-3 text-sm">
    <label className="grid gap-1">
      <span className="font-medium">{param.label || param.name}{param.kind === "duration" && ", мс"}</span>
      {param.kind === "bool"
        ? <select className="rounded border bg-background p-1" disabled={busy} value={String(draft)}
            onChange={e => { setError(""); setDraft(e.target.value === "true"); }}>
            <option value="true">Да</option><option value="false">Нет</option>
          </select>
        : <input className="rounded border bg-background p-1" disabled={busy}
            inputMode={param.kind === "int" || param.kind === "duration" ? "numeric" : "decimal"} value={String(draft)}
            onChange={e => { setError(""); setDraft(e.target.value); }} />}
    </label>
    <div className="text-xs text-muted-foreground">
      Сейчас: {showValue(param.value)} · Исходное: {showValue(param.default_value)}
      {param.min !== null && <> · Мин. {param.min}</>}{param.max !== null && <> · Макс. {param.max}</>}
      {param.overridden && <> · Изменено в отладке</>}
    </div>
    {error && <p role="alert" className="text-xs text-destructive">{error}</p>}
    <div className="flex flex-wrap gap-2">
      <Button size="sm" type="submit" disabled={busy}>Применить</Button>
      <Button size="sm" type="button" variant="outline" disabled={busy || !param.overridden}
        onClick={() => { setError(""); onApply(null); }}>Вернуть исходное</Button>
    </div>
  </form>;
}

export function DebugParamsDialog({ block, onClose }: { block: string; onClose: () => void }) {
  const [data, setData] = useState<DebugParams>();
  const [refresh, setRefresh] = useState(0);
  const [error, setError] = useState("");
  const [pending, setPending] = useState(false);
  const token = useRef<object>();
  const writing = useRef(false);
  useEffect(() => {
    const request = {};
    token.current = request;
    writing.current = false;
    setPending(false);
    setData(undefined);
    setError("");
    void api.debugParams(block).then(next => {
      if (token.current === request) setData(next);
    }, e => {
      if (token.current === request) setError(errorText(e));
    });
    return () => { token.current = undefined; };
  }, [block, refresh]);

  async function apply(param: string, value: boolean | number | null) {
    const request = token.current;
    if (!request || !data || writing.current) return;
    writing.current = true;
    setPending(true);
    setError("");
    try {
      const result = await api.debugSetParam(data.session_id, block, param, value);
      if (token.current !== request) return;
      setData(current => current && ({
        ...current, params: current.params.map(row => row.name === param ? { ...row, ...result } : row),
      }));
    } catch (e) {
      if (token.current === request) setError(errorText(e));
    } finally {
      if (token.current === request) {
        writing.current = false;
        setPending(false);
      }
    }
  }

  return <div className="fixed inset-0 z-[100] grid place-items-center bg-black/45 p-4"
      onKeyDown={e => {
        if (e.key === "Escape") { e.stopPropagation(); onClose(); }
        if (e.key !== "Tab") return;
        const controls = e.currentTarget.querySelectorAll<HTMLElement>("button:not(:disabled), input:not(:disabled), select:not(:disabled)");
        const first = controls[0];
        const last = controls[controls.length - 1];
        if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last?.focus(); }
        if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first?.focus(); }
      }}>
    <section role="dialog" aria-modal="true" aria-labelledby="debug-param-title" aria-busy={pending}
        className="max-h-full w-full max-w-lg overflow-auto rounded-lg border bg-background p-4 shadow-xl">
      <header className="mb-3 flex items-center justify-between gap-3">
        <h2 id="debug-param-title" className="font-semibold">Параметры отладки: {block}</h2>
        <div className="flex gap-2">
          <Button type="button" size="sm" variant="outline" disabled={pending || (!data && !error)}
            onClick={() => setRefresh(n => n + 1)}>Перечитать</Button>
          <Button autoFocus type="button" size="sm" variant="outline" onClick={onClose}>Закрыть</Button>
        </div>
      </header>
      <p className="mb-3 text-sm text-muted-foreground">
        Проект не меняется. Исходное значение возвращается после сброса параметра или перезапуска модуля. Закрытие окна и отключение отладки не сбрасывают значение.
      </p>
      {!data && !error && <p role="status">Читаю параметры…</p>}
      {pending && <p role="status">Жду подтверждения платы…</p>}
      {error && <p role="alert" className="mb-3 break-words text-sm text-destructive">{error}</p>}
      {data && data.params.length === 0 && <p>У этого блока нет параметров, доступных для изменения в отладке.</p>}
      <div className="grid gap-2">
        {data?.params.map(param =>
          <DebugParamRow key={param.name} param={param} busy={pending}
            onApply={value => void apply(param.name, value)} />)}
      </div>
    </section>
  </div>;
}
