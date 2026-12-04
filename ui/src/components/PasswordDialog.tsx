import { useState, type FormEvent } from "react";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";

export interface PasswordDialogProps {
  title: string;
  hint: string;
  /** Shown under the field, e.g. after a refused password. */
  error?: string;
  onSubmit: (password: string) => void;
  onCancel: () => void;
}

/** A modal asking for the password of the project on the board. Enter confirms, Esc cancels. */
export function PasswordDialog({ title, hint, error, onSubmit, onCancel }: PasswordDialogProps) {
  const [password, setPassword] = useState("");

  const submit = (e: FormEvent) => {
    e.preventDefault();
    onSubmit(password);
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onCancel();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") onCancel();
      }}
    >
      <Card role="dialog" aria-modal="true" aria-labelledby="password-dialog-title" className="w-full max-w-[360px]">
        <CardHeader className="px-4 py-2.5">
          <CardTitle id="password-dialog-title" className="text-sm">
            {title}
          </CardTitle>
        </CardHeader>
        <CardContent>
          <form className="flex flex-col gap-3" onSubmit={submit}>
            <p className="text-xs text-muted-foreground">{hint}</p>
            <label className="flex flex-col gap-0.5 text-xs">
              <span className="text-muted-foreground">Пароль</span>
              <input
                type="password"
                autoFocus
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                className="h-7 w-full rounded-md border border-input bg-background px-2 text-xs text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring"
              />
            </label>
            {error && (
              <div role="alert" className="text-xs text-destructive">
                {error}
              </div>
            )}
            <div className="flex justify-end gap-2">
              <Button type="button" variant="outline" onClick={onCancel}>
                Отмена
              </Button>
              <Button type="submit">Выгрузить</Button>
            </div>
          </form>
        </CardContent>
      </Card>
    </div>
  );
}
