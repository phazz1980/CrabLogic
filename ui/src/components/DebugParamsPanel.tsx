import { useEffect, useRef, useState, type FormEvent } from "react";
import * as api from "@crab/shared/api";
import type { DebugParam, DebugParams } from "@crab/shared/api";
import type { WriteParam } from "@/debugChanges";
import { ParamField } from "@/logic/PropertiesPanel";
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

  return <form onSubmit={submit} className="grid gap-1 rounded-md border p-2 text-xs">
    <label className="grid grid-cols-[minmax(0,1fr)_minmax(0,1fr)] items-center gap-2">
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

const inflightReads = new Map<string, Promise<DebugParams>>();

function readDebugParams(block: string): Promise<DebugParams> {
  const existing = inflightReads.get(block);
  if (existing) return existing;
  const promise = api.debugParams(block).finally(() => {
    if (inflightReads.get(block) === promise) inflightReads.delete(block);
  });
  inflightReads.set(block, promise);
  return promise;
}

export function DebugParamsPanel({ block, info, write }: { block: string; info?: api.BlockInfo; write: WriteParam }) {
  const [data, setData] = useState<DebugParams>();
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
    void readDebugParams(block).then(next => {
      if (token.current === request) setData(next);
    }, e => {
      if (token.current === request) setError(errorText(e));
    });
    return () => { token.current = undefined; };
  }, [block]);

  async function apply(param: string, value: boolean | number | null) {
    const request = token.current;
    const spec = data?.params.find(row => row.name === param);
    if (!request || !data || !spec || !info || writing.current) return;
    writing.current = true;
    setPending(true);
    setError("");
    try {
      const result = await write(data.session_id, block, info.kind, spec, value);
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

  return <section aria-busy={pending} className="grid gap-2 text-xs">
      <div>
        <span>Проект не меняется. Значения действуют до сброса или перезапуска модуля.</span>
      </div>
      {!data && !error && <p role="status">Читаю параметры…</p>}
      {pending && <p role="status">Жду подтверждения платы…</p>}
      {error && <p role="alert" className="mb-3 break-words text-sm text-destructive">{error}</p>}
      {data && data.params.length === 0 && <p>У этого блока нет параметров, доступных для изменения в отладке.</p>}
      {data?.params.map(param =>
        <DebugParamRow key={param.name} param={param} busy={pending || !info}
          onApply={value => void apply(param.name, value)} />)}
      {data && info?.params.filter(p => !data.params.some(row => row.name === p.name)).map(p =>
        <fieldset key={p.name} disabled className="min-w-0 opacity-60">
          <ParamField param={p} onCommit={() => {}} />
        </fieldset>)}
    </section>;
}
