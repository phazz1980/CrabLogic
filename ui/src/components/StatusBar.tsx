import { LoaderCircle } from "lucide-react";
import type { JobEvent, Status } from "@crab/shared/api";
import { cn } from "@/lib/utils";

export interface StatusMessage {
  kind: "info" | "error";
  text: string;
}

export interface StatusBarProps {
  status: Status | null;
  message: StatusMessage | null;
  /** The last job (upload or flash): a spinner while it runs, its result at the end. */
  job: JobEvent | null;
  /** Network address of the connected board; shown as a link to its web page. */
  boardAddress?: string | null;
  onBoardAddress?: (ip: string) => void;
}

/** Bottom status bar matching egui: project name, blocks count, errors count, active job and version. */
export function StatusBar({ status, message, job, boardAddress, onBoardAddress }: StatusBarProps) {
  return (
    <footer className="flex h-6 shrink-0 items-center gap-3 border-t border-border bg-card px-3 text-xs text-card-foreground">
      <span className="min-w-0 max-w-[35%] truncate text-muted-foreground" title={status?.path ?? ""}>
        {`Проект: ${status?.name ?? "не открыт"}`}
      </span>
      {status?.dirty && (
        <span className="shrink-0 font-medium text-(--md-warning)" title="Есть несохранённые изменения">
          ●
        </span>
      )}
      <span className="h-3.5 w-px shrink-0 bg-border" />
      <span className="shrink-0 text-muted-foreground">{`Блоков: ${status?.blocks_count ?? 0}`}</span>
      {status && status.errors_count > 0 && (
        <>
          <span className="h-3.5 w-px shrink-0 bg-border" />
          <span className="shrink-0 font-medium text-destructive">{`Ошибок в схеме: ${status.errors_count}`}</span>
        </>
      )}
      {boardAddress && (
        <>
          <span className="h-3.5 w-px shrink-0 bg-border" />
          <button
            type="button"
            className="shrink-0 text-primary underline-offset-2 hover:underline"
            title="Адрес платы в сети. Щелчок открывает её страницу в браузере"
            onClick={() => onBoardAddress?.(boardAddress)}
          >
            {`Плата: ${boardAddress}`}
          </button>
        </>
      )}
      {job && (
        <span
          className={cn(
            "flex min-w-0 max-w-[30%] shrink-0 items-center gap-1.5 truncate",
            job.state === "error" && "text-destructive",
            job.state === "ok" && "text-primary",
            job.state === "running" && "text-muted-foreground",
          )}
          title={job.text}
        >
          {job.state === "running" && <LoaderCircle className="size-3 shrink-0 animate-spin" aria-hidden="true" />}
          <span className="truncate">{job.text}</span>
        </span>
      )}
      <span
        role="status"
        aria-live="polite"
        title={message?.text ?? ""}
        className={cn(
          "min-w-0 flex-1 truncate text-right",
          message?.kind === "error" ? "text-destructive" : "text-muted-foreground",
        )}
      >
        {message?.text ?? ""}
      </span>
      {status?.version && (
        <span className="shrink-0 text-muted-foreground">{`v${status.version}`}</span>
      )}
    </footer>
  );
}
