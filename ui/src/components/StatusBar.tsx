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
}

/** Bottom status bar: project path, unsaved mark and the message of the last action. */
export function StatusBar({ status, message, job }: StatusBarProps) {
  return (
    <footer className="flex h-7 shrink-0 items-center gap-4 border-t border-border bg-card px-3 text-xs text-card-foreground">
      <span className="min-w-0 max-w-[40%] truncate text-muted-foreground" title={status?.path ?? ""}>
        {status?.path ?? "Файл не сохранён"}
      </span>
      {status?.dirty && (
        <span className="shrink-0 text-(--md-warning) font-medium" title="Есть несохранённые изменения">
          ● изменено
        </span>
      )}
      {job && (
        <span
          className={cn(
            "flex min-w-0 max-w-[35%] shrink-0 items-center gap-1.5 truncate",
            job.state === "error" && "text-destructive",
            job.state === "ok" && "text-primary",
            job.state === "running" && "text-muted-foreground",
          )}
          title={job.text}
        >
          {job.state === "running" && <LoaderCircle className="size-3.5 shrink-0 animate-spin" aria-hidden="true" />}
          <span className="truncate">{job.text}</span>
        </span>
      )}
      <span
        role="status"
        aria-live="polite"
        className={cn(
          "min-w-0 flex-1 truncate text-right",
          message?.kind === "error" ? "text-destructive" : "text-muted-foreground",
        )}
      >
        {message?.text ?? ""}
      </span>
    </footer>
  );
}
