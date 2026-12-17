import type { DebugFrame } from "@crab/shared/api";

interface DebugActivationState {
  force: boolean;
  connected: boolean;
  simulating: boolean;
}

interface DebugActivationEffects {
  confirm(message: string): boolean;
  connect(link: string | null): Promise<DebugFrame>;
  disconnect(): Promise<void>;
  stopSimulation(): Promise<void>;
  upload(link: string | null, debug: true): Promise<unknown>;
  applyFrame(frame: DebugFrame): void;
  showInfo(message: string): void;
}

/** User's debug button action. Upload itself closes the existing session after it is accepted. */
export async function runDebugActivation(
  link: string | null,
  { force, connected, simulating }: DebugActivationState,
  { confirm, connect, disconnect, stopSimulation, upload, applyFrame, showInfo }: DebugActivationEffects,
): Promise<void> {
  if (force) {
    const effect = connected
      ? "\nТекущий сеанс отладки завершится; после загрузки редактор подключится снова."
      : simulating
        ? "\nСимуляция будет остановлена."
        : "";
    if (!confirm("Перезалить текущую схему на плату с отладкой?\n\nМодули будут заменены, даже если схема совпадает." + effect)) return;
    if (simulating) await stopSimulation();
    showInfo("Загружаю схему для отладки…");
    // The CLI sends every module for an explicit upload, including an identical image.
    await upload(link, true);
    return;
  }

  if (connected) {
    if (confirm("Отключиться от отладки?")) await disconnect();
    return;
  }

  if (simulating) {
    if (!confirm("Остановить симуляцию и подключиться к отладке на плате?")) return;
    await stopSimulation();
  }

  const frame = await connect(link);
  if (!frame.stale) {
    applyFrame(frame);
    if (frame.online) showInfo("Проект совпадает с платой");
    return;
  }

  // This was a new probe, not an existing user session; release it even if upload is declined.
  await disconnect();
  if (!confirm("Схема в редакторе отличается от программы на плате.\n\nЗагрузить текущую схему на плату и включить отладку?")) {
    showInfo("Загрузка отменена. Программа на плате не изменена.");
    return;
  }
  showInfo("Загружаю схему для отладки…");
  await upload(link, true);
}
