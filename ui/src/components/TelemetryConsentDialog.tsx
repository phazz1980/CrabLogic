import { useEffect, useState } from "react";
import * as api from "@crab/shared/api";
import { shouldAskConsent } from "@crab/shared/telemetry";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";

/** The JSON that would be sent, in a scrollable block. */
export function TelemetryPreview() {
  const [text, setText] = useState("Загрузка…");
  useEffect(() => {
    api
      .telemetryPreview()
      .then((v) => setText(JSON.stringify(v, null, 2)))
      .catch((e: unknown) => setText(String(e)));
  }, []);
  return (
    <pre className="max-h-48 overflow-auto rounded-md border border-input bg-muted/40 p-2 text-[11px]">{text}</pre>
  );
}

/** First-run modal: asks for consent to anonymous statistics while the answer is "unknown". */
export function TelemetryConsentDialog() {
  const [ask, setAsk] = useState(false);
  const [preview, setPreview] = useState(false);

  useEffect(() => {
    let alive = true;
    api
      .telemetryConsent()
      .then((c) => {
        if (alive) setAsk(shouldAskConsent(c));
      })
      .catch(() => undefined);
    return () => {
      alive = false;
    };
  }, []);

  if (!ask) return null;

  const answer = (yes: boolean) => {
    setAsk(false);
    void api.telemetrySetConsent(yes).catch(() => undefined);
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4">
      <Card role="dialog" aria-modal="true" aria-labelledby="telemetry-dialog-title" className="w-full max-w-[420px]">
        <CardHeader className="px-4 py-2.5">
          <CardTitle id="telemetry-dialog-title" className="text-sm">
            Помочь развитию CrabLogic?
          </CardTitle>
        </CardHeader>
        <CardContent className="flex flex-col gap-3">
          <p className="text-xs text-muted-foreground">
            Программа может отправлять анонимную статистику: версия, ОС, типы плат и блоков, коды ошибок. Без имён
            проектов, паролей и содержимого схем. Можно изменить в настройках.
          </p>
          <button
            type="button"
            onClick={() => setPreview((p) => !p)}
            className="w-fit text-xs text-primary underline-offset-2 hover:underline"
          >
            Показать, что отправляется
          </button>
          {preview && <TelemetryPreview />}
          <div className="flex justify-end gap-2">
            <Button type="button" variant="outline" onClick={() => answer(false)}>
              Нет, спасибо
            </Button>
            <Button type="button" onClick={() => answer(true)}>
              Разрешить
            </Button>
          </div>
        </CardContent>
      </Card>
    </div>
  );
}
