import { useCallback, useEffect, useRef, useState } from "react";
import * as api from "@crab/shared/api";
import { type Change, type WriteParam, displayValue, saveChanges, readChanges, recordChange, storeChanges } from "@/debugChanges";
import { Button } from "@/components/ui/button";

type Reason = "stop" | "lost" | "restore";

export function useDebugChanges(status: api.Status | null, connected: boolean, disconnect: () => Promise<void>,
  reload: () => Promise<void>, showError: (e: unknown) => void, showInfo: (text: string) => void) {
  const path = status?.path;
  const projectKey = path ?? status?.name;
  const rows = useRef<Change[]>([]);
  const [changes, setChanges] = useState<Change[]>([]);
  const [review, setReview] = useState<Reason>();
  const waiting = useRef<(proceed: boolean) => void>();
  const pending = useRef<Promise<unknown>>();
  const previous = useRef(connected);
  const owner = useRef(projectKey);

  useEffect(() => {
    owner.current = projectKey;
    let restored: Change[] = [];
    try {
      if (path) restored = readChanges(localStorage, path);
    } catch (e) { showError(e); }
    rows.current = restored;
    setChanges(restored);
    setReview(restored.length ? "restore" : undefined);
    return () => {
      waiting.current?.(false);
      waiting.current = undefined;
    };
  }, [projectKey, path, showError]);

  const update = useCallback((next: Change[]) => {
    rows.current = next;
    setChanges(next);
    try {
      if (path) storeChanges(localStorage, path, next);
    } catch {
      showError("Не удалось записать параметры отладки на диск. Оставьте редактор открытым.");
    }
  }, [path, showError]);

  // The write belongs to the project, even if its properties window has already closed.
  const write = useCallback<WriteParam>(async (session, block, blockKind, param, value) => {
    if (pending.current) throw new Error("Дождитесь подтверждения предыдущей записи.");
    const operation = api.debugSetParam(session, block, param.name, value).then(result => {
      if (owner.current === projectKey) {
        const { name, label, kind, default_value } = param;
        update(recordChange(rows.current, { block, blockKind, name, label, kind, default_value, value: result.value }));
      }
      return result;
    });
    pending.current = operation;
    try { return await operation; }
    finally { pending.current = undefined; }
  }, [projectKey, update]);

  useEffect(() => {
    const lost = previous.current && !connected;
    previous.current = connected;
    if (!lost) return;
    const check = () => {
      if (rows.current.length && !waiting.current) setReview("lost");
    };
    if (pending.current) void pending.current.then(check, check);
    else check();
  }, [connected]);

  const stop = useCallback(async () => {
    if (pending.current) await pending.current.catch(() => undefined);
    if (!rows.current.length) {
      await disconnect();
      return true;
    }
    if (waiting.current) return false;
    return new Promise<boolean>(resolve => {
      waiting.current = resolve;
      setReview("stop");
    });
  }, [disconnect]);

  function finish(proceed: boolean) {
    setReview(undefined);
    waiting.current?.(proceed);
    waiting.current = undefined;
  }

  async function decide(selected: Change[] | null) {
    if (!status || owner.current !== projectKey) throw new Error("Проект недоступен.");
    if (selected) {
      try {
        await saveChanges(selected, status, disconnect);
      } finally {
        await reload();
      }
      showInfo(path ? "Параметры отладки сохранены в проекте." : "Параметры перенесены в проект. Сохраните проект в файл.");
    } else {
      await disconnect();
    }
    update([]);
    finish(true);
  }

  const dialog = review && changes.length ? (
    <ReviewChanges rows={changes} reason={review} connected={connected} dirty={!!status?.dirty}
      savedProject={!!path} cancel={() => finish(false)} decide={decide} />
  ) : null;
  const reminder = !review && !connected && changes.length > 0 && (
    <button className="bg-amber-100 px-3 py-1 text-sm text-amber-950" onClick={() => setReview("restore")}>
      Параметры отладки ({changes.length}) · Просмотреть изменения
    </button>
  );
  return { write, stop, dialog, reminder };
}

function ReviewChanges({ rows, reason, connected, dirty, savedProject, cancel, decide }: {
  rows: Change[]; reason: Reason; connected: boolean; dirty: boolean; savedProject: boolean;
  cancel: () => void; decide: (selected: Change[] | null) => Promise<void>;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const [excluded, setExcluded] = useState(new Set<Change>());
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    const dialog = ref.current!;
    dialog.showModal();
    return () => dialog.close();
  }, []);
  async function submit(selected: Change[] | null) {
    setBusy(true);
    try { await decide(selected); }
    catch (e) { setError(e instanceof Error ? e.message : String(e)); }
    finally { setBusy(false); }
  }
  const selected = rows.filter(row => !excluded.has(row));
  return <dialog ref={ref} aria-labelledby="changes-title" onCancel={e => { e.preventDefault(); if (!busy) cancel(); }}
    className="m-auto w-[min(38rem,95vw)] rounded-lg border bg-background p-5 text-sm text-foreground shadow-xl backdrop:bg-black/50">
    <h2 id="changes-title" className="mb-2 text-base font-semibold">Сохранить изменённые параметры в проекте?</h2>
    <p className="mb-3 text-muted-foreground">
      {reason === "lost" ? "Связь прервалась. " : reason === "restore" ? "Восстановлены изменения отладки. " : ""}
      Показаны последние значения, подтверждённые платой. {connected && "Чтобы продолжить отладку, нажмите «Отмена»."}
      {savedProject && dirty && " Вместе с параметрами сохранятся и другие правки проекта."}
      {!savedProject && " После переноса сохраните проект в файл."}
    </p>
    <div className="max-h-[48vh] overflow-auto">
      <table className="w-full text-left">
        <thead className="sticky top-0 bg-background"><tr><th /><th>Блок</th><th>Параметр</th><th>Было</th><th>Стало</th></tr></thead>
        <tbody>{rows.map(row => <tr key={JSON.stringify([row.block, row.name])} className="border-t">
          <td className="py-2 pr-2"><input type="checkbox" disabled={busy} checked={!excluded.has(row)}
            aria-label={row.block + " " + row.label} onChange={e => {
              const next = new Set(excluded);
              if (e.target.checked) next.delete(row); else next.add(row);
              setExcluded(next);
            }} /></td>
          <td>{row.block}</td><td>{row.label || row.name}</td>
          <td>{displayValue(row, row.default_value)}</td><td>{displayValue(row, row.value)}</td>
        </tr>)}</tbody>
      </table>
    </div>
    {error && <p role="alert" className="mt-2 text-destructive">{error}</p>}
    <div className="mt-4 flex flex-wrap justify-end gap-2">
      <Button size="sm" variant="outline" disabled={busy} onClick={cancel}>{connected ? "Отмена" : "Позже"}</Button>
      <Button size="sm" variant="outline" disabled={busy} onClick={() => void submit(null)}>Не сохранять</Button>
      <Button size="sm" disabled={busy || !selected.length} onClick={() => void submit(selected)}>Сохранить</Button>
    </div>
  </dialog>;
}
