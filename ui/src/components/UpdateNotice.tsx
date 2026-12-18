import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Button } from "@/components/ui/button";
import { isSkippedUpdate, skipUpdate } from "@/components/updateSkip";

/** Bytes of the archive downloaded so far; `total` is null when the server does not say. */
interface DownloadProgress {
  received: number;
  total: number | null;
}

const mb = (bytes: number) => (bytes / 1048576).toFixed(1);
const compactButton = "h-7 px-2 text-xs";

/** Fired by «Справка → Проверить обновления»: the check runs and always answers. */
export const CHECK_UPDATE_EVENT = "crab-check-update";

/** Delay of the check at start, so it does not compete with opening the project. */
const START_DELAY_MS = 8000;
/** The silent check repeats while the program stays open. */
const PERIOD_MS = 6 * 60 * 60 * 1000;

interface UpdateInfo {
  current: string;
  latest: string;
  newer: boolean;
  url: string;
  notes: string[];
  /** Archive of the release: the button downloads and installs it. */
  asset_url?: string | null;
}

type Shown = { kind: "installing" } | { kind: "checking" } | { kind: "newer"; info: UpdateInfo } | { kind: "same"; version: string } | { kind: "error"; text: string };

const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/**
 * Looks for a newer release on GitHub: silently at start (only a newer version is shown) and on
 * demand from the Help menu (every answer is shown).
 */
export function UpdateNotice() {
  const [shown, setShown] = useState<Shown | null>(null);
  const [progress, setProgress] = useState<DownloadProgress | null>(null);
  // A version the user postponed is not offered again by the periodic check.
  const postponed = useRef<string | null>(null);

  const check = useCallback(async (manual: boolean) => {
    if (!isTauri()) return;
    if (manual) setShown({ kind: "checking" });
    try {
      const info = await invoke<UpdateInfo>("check_update");
      if (info.newer) {
        if (manual || (postponed.current !== info.latest && !isSkippedUpdate(info.latest))) {
          setShown({ kind: "newer", info });
        }
      }
      else setShown(manual ? { kind: "same", version: info.current } : null);
    } catch (e) {
      setShown(manual ? { kind: "error", text: String(e) } : null);
    }
  }, []);

  useEffect(() => {
    const timer = window.setTimeout(() => void check(false), START_DELAY_MS);
    const periodic = window.setInterval(() => void check(false), PERIOD_MS);
    const onManual = () => void check(true);
    window.addEventListener(CHECK_UPDATE_EVENT, onManual);
    return () => {
      window.clearTimeout(timer);
      window.clearInterval(periodic);
      window.removeEventListener(CHECK_UPDATE_EVENT, onManual);
    };
  }, [check]);

  if (!shown) return null;
  const close = () => setShown(null);
  const install = async (url: string) => {
    setProgress(null);
    setShown({ kind: "installing" });
    const unlisten = await listen<DownloadProgress>("update-progress", (e) => setProgress(e.payload));
    try {
      await invoke("install_update", { url });
    } catch (e) {
      setShown({ kind: "error", text: String(e) });
    } finally {
      unlisten();
    }
  };
  const percent = progress?.total ? Math.min(100, (progress.received / progress.total) * 100) : null;
  return (
    <div
      role="status"
      className="selectable fixed right-3 bottom-9 z-40 w-96 max-w-[calc(100vw-1.5rem)] rounded-md border bg-card p-3 text-sm text-card-foreground shadow-lg"
    >
      {shown.kind === "installing" && (
        <>
          <div className="font-medium">Скачиваю и устанавливаю обновление…</div>
          <div className="text-xs text-muted-foreground">Программа перезапустится сама. Не закрывайте её.</div>
          {progress && (
            <div className="mt-2">
              <div className="h-2 w-full overflow-hidden rounded bg-muted">
                <div
                  className={`h-full bg-primary transition-[width] ${percent === null ? "animate-pulse" : ""}`}
                  style={{ width: percent === null ? "100%" : `${percent}%` }}
                />
              </div>
              <div className="mt-1 text-xs text-muted-foreground">
                {progress.total
                  ? `${mb(progress.received)} из ${mb(progress.total)} МБ`
                  : `${mb(progress.received)} МБ`}
              </div>
            </div>
          )}
        </>
      )}
      {shown.kind === "checking" && <div className="font-medium">Проверяю обновления…</div>}
      {shown.kind === "newer" && (
        <>
          <div className="font-medium">Вышла версия {shown.info.latest}</div>
          <div className="text-xs text-muted-foreground">Сейчас установлена {shown.info.current}.</div>
          {shown.info.notes.length > 0 && (
            <ul className="mt-2 max-h-40 list-disc space-y-1 overflow-y-auto pl-4 text-xs">
              {shown.info.notes.map((n) => (
                <li key={n}>{n}</li>
              ))}
            </ul>
          )}
          <div className="mt-2 flex flex-wrap justify-end gap-1.5">
            <Button
              type="button"
              size="sm"
              className={compactButton}
              variant="outline"
              onClick={() => {
                postponed.current = shown.info.latest;
                close();
              }}
            >
              Позже
            </Button>
            <Button
              type="button"
              size="sm"
              className={compactButton}
              variant="outline"
              onClick={() => {
                postponed.current = shown.info.latest;
                skipUpdate(shown.info.latest);
                close();
              }}
            >
              Больше не показывать
            </Button>
            <Button
              type="button"
              size="sm"
              className={compactButton}
              variant={shown.info.asset_url ? "outline" : "default"}
              onClick={() => {
                void invoke("open_release_page", { tag: `v${shown.info.latest}` });
                close();
              }}
            >
              Открыть страницу
            </Button>
            {shown.info.asset_url && (
              <Button type="button" size="sm" className={compactButton} onClick={() => void install(shown.info.asset_url!)}>
                Скачать и установить
              </Button>
            )}
          </div>
        </>
      )}
      {shown.kind === "same" && (
        <>
          <div className="font-medium">Установлена последняя версия ({shown.version})</div>
          <div className="mt-3 flex justify-end">
            <Button type="button" size="sm" className={compactButton} onClick={close}>
              Закрыть
            </Button>
          </div>
        </>
      )}
      {shown.kind === "error" && (
        <>
          <div className="font-medium text-destructive">Не удалось проверить обновления</div>
          <div className="mt-1 text-xs">{shown.text}</div>
          <div className="mt-3 flex justify-end">
            <Button type="button" size="sm" className={compactButton} onClick={close}>
              Закрыть
            </Button>
          </div>
        </>
      )}
    </div>
  );
}
