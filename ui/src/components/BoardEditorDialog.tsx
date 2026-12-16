import { useEffect, useRef, useState } from "react";
import { ChevronDown, Plus, Trash2, X } from "lucide-react";
import * as api from "@crab/shared/api";
import type { BoardDef, BoardPin, BoardSummary, ChipPinOption, PinFunction } from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Separator } from "@/components/ui/separator";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { cn } from "@/lib/utils";

function errorText(e: unknown): string {
  if (e instanceof Error) return e.message;
  return String(e);
}

const CHIPS: readonly { id: string; label: string; fqbn: string }[] = [
  { id: "esp32", label: "ESP32", fqbn: "esp32:esp32:esp32" },
  { id: "esp32c3", label: "ESP32-C3", fqbn: "esp32:esp32:esp32c3" },
  { id: "esp32s3", label: "ESP32-S3", fqbn: "esp32:esp32:esp32s3" },
  { id: "esp32c6", label: "ESP32-C6", fqbn: "esp32:esp32:esp32c6" },
];

/** All known FQBN boards offered in «Плата (FQBN) ▾» and «Создать на основе ▾». */
const FQBN_TEMPLATES: readonly { name: string; chip: string; fqbn: string }[] = [
  { name: "ESP32 Dev Module", chip: "esp32", fqbn: "esp32:esp32:esp32" },
  { name: "ESP32-S2 Dev Module", chip: "esp32", fqbn: "esp32:esp32:esp32s2" },
  { name: "ESP32-S3 Dev Module", chip: "esp32s3", fqbn: "esp32:esp32:esp32s3" },
  { name: "ESP32-C6 Dev Module", chip: "esp32c6", fqbn: "esp32:esp32:esp32c6" },
  { name: "ESP32-C3 Dev Module", chip: "esp32c3", fqbn: "esp32:esp32:esp32c3" },
  { name: "DOIT ESP32 DEVKIT V1", chip: "esp32", fqbn: "esp32:esp32:esp32doit-devkit-v1" },
  { name: "NodeMCU-32S", chip: "esp32", fqbn: "esp32:esp32:nodemcu-32s" },
  { name: "WEMOS LOLIN32", chip: "esp32", fqbn: "esp32:esp32:lolin32" },
  { name: "ESP32-C3 Super Mini", chip: "esp32c3", fqbn: "esp32:esp32:esp32c3" },
];

const DEMO_BOARD_PINS: BoardPin[] = [
  { gpio: 32, name: "IN1", note: "Цифровой вход 1", busy: null, functions: ["din"] },
  { gpio: 33, name: "IN2", note: "Цифровой вход 2", busy: null, functions: ["din"] },
  { gpio: 34, name: "IN3", note: "Цифровой вход 3 (только вход)", busy: null, functions: ["din"] },
  { gpio: 35, name: "IN4", note: "Цифровой вход 4 (только вход)", busy: null, functions: ["din"] },
  { gpio: 25, name: "RL1", note: "Реле 1", busy: null, functions: ["dout"] },
  { gpio: 26, name: "RL2", note: "Реле 2", busy: null, functions: ["dout"] },
  { gpio: 27, name: "RL3", note: "Реле 3", busy: null, functions: ["dout"] },
  { gpio: 14, name: "RL4", note: "Реле 4", busy: null, functions: ["dout"] },
];

const DEMO_DOCS = `# Демо: 4 входа, 4 реле

Учебная плата на базе ESP32:
- **IN1–IN4** (GPIO32, GPIO33, GPIO34, GPIO35) — цифровые входы.
- **RL1–RL4** (GPIO25, GPIO26, GPIO27, GPIO14) — релейные выходы.
`;

const FN_LABELS: readonly { fn: PinFunction; label: string }[] = [
  { fn: "din", label: "Вход" },
  { fn: "dout", label: "Выход" },
  { fn: "pwm", label: "ШИМ" },
  { fn: "adc", label: "АЦП" },
  { fn: "dac", label: "ЦАП" },
];

const FIELD_CLASS =
  "h-8 w-full rounded-md border border-input bg-background px-2.5 text-sm text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring";

function nextFreeId(existing: BoardSummary[]): string {
  const taken = new Set(existing.map((b) => b.id));
  for (let i = 1; i < 1000; i += 1) {
    const id = `board_${i}`;
    if (!taken.has(id)) return id;
  }
  return "board_new";
}

export interface BoardEditorDialogProps {
  /** `null` creates a new user board; a string edits that user board id. */
  boardId: string | null;
  onClose: () => void;
  onSaved: (id: string) => void;
  onDeleted?: (id: string) => void;
}

/** Modal editor of user boards matching the egui layout (4 tabs + footer + «Создать на основе»). */
export function BoardEditorDialog({ boardId, onClose, onSaved, onDeleted }: BoardEditorDialogProps) {
  const [editingId, setEditingId] = useState<string | null>(boardId);
  const isNew = editingId === null;

  const [tab, setTab] = useState<"board" | "pins" | "devices" | "docs">("board");
  const [def, setDef] = useState<BoardDef | null>(
    isNew
      ? {
          board: { id: "board_1", name: "", chip: "esp32", fqbn: "esp32:esp32:esp32", version: 1 },
          pin: [],
          device: [],
        }
      : null,
  );
  const [docs, setDocs] = useState("");
  const [dir, setDir] = useState<string | null>(null);
  const [chipPins, setChipPins] = useState<ChipPinOption[]>([]);
  const [userBoards, setUserBoards] = useState<BoardSummary[]>([]);
  const [basedOpen, setBasedOpen] = useState(false);
  const [fqbnMenuOpen, setFqbnMenuOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const basedRef = useRef<HTMLDivElement>(null);
  const fqbnRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let alive = true;
    api
      .boardList()
      .then((list) => {
        if (!alive) return;
        setUserBoards(list);
        if (boardId === null) {
          setDef((prev) =>
            prev && prev.board.id === "board_1"
              ? { ...prev, board: { ...prev.board, id: nextFreeId(list) } }
              : prev,
          );
        }
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [boardId]);

  useEffect(() => {
    if (!editingId) return;
    let alive = true;
    api
      .boardGet(editingId)
      .then((record) => {
        if (!alive) return;
        setDef({ ...record.def, pin: record.def.pin ?? [], device: record.def.device ?? [] });
        setDocs(record.docs);
        setDir(record.dir);
      })
      .catch((e: unknown) => {
        if (alive) setError(errorText(e));
      });
    return () => {
      alive = false;
    };
  }, [editingId]);

  const chip = def?.board.chip ?? "esp32";
  useEffect(() => {
    let alive = true;
    api
      .boardChipPins(chip)
      .then((list) => {
        if (alive) setChipPins(list);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [chip]);

  useEffect(() => {
    if (!basedOpen && !fqbnMenuOpen) return;
    const onDown = (e: MouseEvent) => {
      if (basedOpen && basedRef.current && !basedRef.current.contains(e.target as Node)) {
        setBasedOpen(false);
      }
      if (fqbnMenuOpen && fqbnRef.current && !fqbnRef.current.contains(e.target as Node)) {
        setFqbnMenuOpen(false);
      }
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [basedOpen, fqbnMenuOpen]);

  const pins = def?.pin ?? [];
  const devices = def?.device ?? [];

  const updatePin = (index: number, patch: Partial<BoardPin>) => {
    if (!def) return;
    const next = pins.map((p, i) => (i === index ? { ...p, ...patch } : p));
    setDef({ ...def, pin: next });
  };

  const addPin = () => {
    if (!def) return;
    const used = new Set(pins.map((p) => p.gpio));
    const free = chipPins.find((p) => !used.has(p.gpio)) ?? chipPins[0];
    if (!free) return;
    setDef({
      ...def,
      pin: [...pins, { gpio: free.gpio, name: "", note: free.note, busy: null, functions: null }],
    });
  };

  const toggleFn = (index: number, fn: PinFunction, supported: PinFunction[]) => {
    const row = pins[index];
    if (!row) return;
    const current = row.functions ?? supported;
    const has = current.includes(fn);
    const next = has ? current.filter((f) => f !== fn) : supported.filter((f) => f === fn || current.includes(f));
    const allSelected = next.length === supported.length && supported.every((f) => next.includes(f));
    updatePin(index, { functions: allSelected ? null : next });
  };

  const applyFqbnTemplate = async (tpl: { name: string; chip: string; fqbn: string }) => {
    setBasedOpen(false);
    setError(null);
    const freeId = nextFreeId(userBoards);
    setEditingId(null);
    setDir(null);
    setDocs("");
    try {
      const cPins = await api.boardChipPins(tpl.chip);
      setDef({
        board: { id: freeId, name: tpl.name, chip: tpl.chip, fqbn: tpl.fqbn, version: 1 },
        pin: cPins.map((cp) => ({
          gpio: cp.gpio,
          name: `GPIO${cp.gpio}`,
          note: cp.note,
          busy: null,
          functions: cp.functions,
        })),
        device: [],
      });
    } catch {
      setDef({
        board: { id: freeId, name: tpl.name, chip: tpl.chip, fqbn: tpl.fqbn, version: 1 },
        pin: [],
        device: [],
      });
    }
  };

  const applyDemoBoard = () => {
    setBasedOpen(false);
    setError(null);
    setEditingId(null);
    setDir(null);
    setDef({
      board: {
        id: nextFreeId(userBoards),
        name: "Демо: 4 входа, 4 реле",
        chip: "esp32",
        fqbn: "esp32:esp32:esp32",
        version: 1,
      },
      pin: DEMO_BOARD_PINS.map((p) => ({ ...p })),
      device: [],
    });
    setDocs(DEMO_DOCS);
  };

  const applyCopyUserBoard = async (sourceId: string) => {
    setBasedOpen(false);
    setError(null);
    try {
      const record = await api.boardGet(sourceId);
      setEditingId(null);
      setDir(null);
      setDef({
        ...record.def,
        board: {
          ...record.def.board,
          id: nextFreeId(userBoards),
          name: `${record.def.board.name} (копия)`,
        },
        pin: (record.def.pin ?? []).map((p) => ({ ...p })),
        device: record.def.device ?? [],
      });
      setDocs(record.docs);
    } catch (e) {
      setError(errorText(e));
    }
  };

  const validationProblem = (() => {
    if (!def) return null;
    if (!def.board.name.trim()) return "Описание: укажите название платы (вкладка «Плата»)";
    if (!/^[a-z0-9_]{1,64}$/.test(def.board.id.trim())) {
      return "Описание: идентификатор должен состоять из строчных латинских букв, цифр и _";
    }
    if (pins.length === 0) return "Описание: добавьте хотя бы один вывод платы (вкладка «Выводы»)";
    return null;
  })();

  const save = async () => {
    if (!def) return;
    setBusy(true);
    setError(null);
    try {
      const cleaned: BoardDef = {
        ...def,
        board: {
          ...def.board,
          id: def.board.id.trim(),
          name: def.board.name.trim(),
          fqbn: def.board.fqbn.trim(),
          version: Math.max(1, Number(def.board.version) || 1),
        },
        pin: pins.map((p) => ({
          gpio: p.gpio,
          name: p.name.trim(),
          note: p.note.trim(),
          busy: p.busy?.trim() || null,
          functions: p.functions ?? null,
        })),
      };
      const savedDir = await api.boardSave(cleaned, docs);
      setDir(savedDir);
      onSaved(cleaned.board.id);
      onClose();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    if (!editingId) return;
    setBusy(true);
    setError(null);
    try {
      await api.boardDelete(editingId);
      onDeleted?.(editingId);
      onClose();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const folderHint = dir ?? `user_library\\boards\\${def?.board.id.trim() || "board_1"}`;
  const titleText = isNew ? "Редактор платы — новая плата" : `Редактор платы — ${def?.board.name || editingId}`;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/45 p-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") onClose();
      }}
    >
      <Card
        role="dialog"
        aria-modal="true"
        aria-labelledby="board-editor-title"
        className="flex max-h-[90vh] w-full max-w-3xl flex-col"
      >
        <CardHeader className="flex flex-row items-center justify-between space-y-0 pb-2">
          <CardTitle id="board-editor-title" className="text-base font-medium">
            {titleText}
          </CardTitle>
          <Button type="button" variant="ghost" size="icon" aria-label="Закрыть" onClick={onClose}>
            <X className="size-4" />
          </Button>
        </CardHeader>

        <CardContent className="flex min-h-0 flex-1 flex-col gap-3">
          {def ? (
            <>
              <Tabs
                value={tab}
                onValueChange={(v) => setTab(v as "board" | "pins" | "devices" | "docs")}
                className="flex min-h-0 flex-1 flex-col"
              >
                <TabsList className="w-fit">
                  <TabsTrigger value="board">Плата</TabsTrigger>
                  <TabsTrigger value="pins">Выводы</TabsTrigger>
                  <TabsTrigger value="devices">Периферия</TabsTrigger>
                  <TabsTrigger value="docs">Описание</TabsTrigger>
                </TabsList>

                <div className="mt-3 min-h-0 flex-1 overflow-y-auto pr-1">
                  <TabsContent value="board" className="mt-0 flex flex-col gap-2.5">
                    <div className="grid grid-cols-[140px_1fr] items-center gap-x-3 gap-y-2.5 text-sm">
                      <span className="text-muted-foreground">Название</span>
                      <input
                        title="Человекочитаемое название платы, отображаемое в списке выбора"
                        value={def.board.name}
                        onChange={(e) => setDef({ ...def, board: { ...def.board, name: e.target.value } })}
                        placeholder="Kincony KC868-A6"
                        className={FIELD_CLASS}
                      />

                      <span className="text-muted-foreground">Идентификатор</span>
                      <input
                        title="Уникальный идентификатор и имя папки платы в user_library/boards/ (только строчные латинские буквы, цифры и _)"
                        value={def.board.id}
                        disabled={!isNew}
                        onChange={(e) => setDef({ ...def, board: { ...def.board, id: e.target.value } })}
                        placeholder="board_1"
                        className={FIELD_CLASS}
                      />

                      <span className="text-muted-foreground">Чип</span>
                      <select
                        title="Семейство микроконтроллера: определяет допустимые GPIO, АЦП, ЦАП и UART"
                        value={def.board.chip}
                        onChange={(e) => {
                          const c = CHIPS.find((x) => x.id === e.target.value);
                          setDef({
                            ...def,
                            board: {
                              ...def.board,
                              chip: e.target.value,
                              fqbn: c ? c.fqbn : def.board.fqbn,
                            },
                          });
                        }}
                        className={cn(FIELD_CLASS, "w-44")}
                      >
                        {CHIPS.map((c) => (
                          <option key={c.id} value={c.id}>
                            {c.label}
                          </option>
                        ))}
                      </select>

                      <span className="text-muted-foreground">Плата (FQBN)</span>
                      <div ref={fqbnRef} className="relative flex items-center gap-1.5">
                        <input
                          title="Полное имя платы для сборки и прошивки (формат пакет:архитектура:плата)"
                          value={def.board.fqbn}
                          onChange={(e) => setDef({ ...def, board: { ...def.board, fqbn: e.target.value } })}
                          className={cn(FIELD_CLASS, "max-w-sm")}
                        />
                        <Button
                          type="button"
                          variant="outline"
                          size="sm"
                          title="Выбрать стандартный FQBN из списка"
                          aria-label="Выбрать FQBN"
                          onClick={() => setFqbnMenuOpen((v) => !v)}
                          className="h-8 px-2"
                        >
                          <ChevronDown className="size-3.5" />
                        </Button>
                        {fqbnMenuOpen && (
                          <div className="absolute left-0 top-full z-30 mt-1 w-64 rounded-lg border border-border bg-popover p-1 text-popover-foreground shadow-md">
                            {FQBN_TEMPLATES.map((t) => (
                              <button
                                key={`${t.name}-${t.fqbn}`}
                                type="button"
                                onClick={() => {
                                  setDef({
                                    ...def,
                                    board: { ...def.board, chip: t.chip, fqbn: t.fqbn },
                                  });
                                  setFqbnMenuOpen(false);
                                }}
                                className="flex w-full items-center justify-between rounded px-2 py-1 text-left text-xs hover:bg-accent"
                              >
                                <span>{t.name}</span>
                              </button>
                            ))}
                          </div>
                        )}
                      </div>

                      <span className="text-muted-foreground">Версия</span>
                      <input
                        type="number"
                        min={1}
                        title="Версия описания платы"
                        value={def.board.version ?? 1}
                        onChange={(e) =>
                          setDef({
                            ...def,
                            board: { ...def.board, version: Math.max(1, Number(e.target.value) || 1) },
                          })
                        }
                        className={cn(FIELD_CLASS, "w-24")}
                      />
                    </div>
                  </TabsContent>

                  <TabsContent value="pins" className="mt-0 flex flex-col gap-2">
                    <div className="flex items-center justify-between">
                      <span className="text-xs text-muted-foreground">
                        Выводы платы ({pins.length})
                      </span>
                      <Button type="button" size="sm" variant="outline" onClick={addPin} className="gap-1">
                        <Plus className="size-3.5" />
                        Вывод
                      </Button>
                    </div>

                    {pins.length === 0 ? (
                      <p className="rounded-md border border-dashed border-border p-3 text-xs text-muted-foreground">
                        Добавьте хотя бы один вывод платы или выберите готовую основу в меню «Создать на основе».
                      </p>
                    ) : (
                      <div className="flex flex-col gap-1.5">
                        {pins.map((pin, idx) => {
                          const chipPin = chipPins.find((p) => p.gpio === pin.gpio);
                          const supported = chipPin?.functions ?? FN_LABELS.map((x) => x.fn);
                          const active = pin.functions ?? supported;
                          return (
                            <div
                              key={idx}
                              className="grid grid-cols-1 items-center gap-1.5 rounded-md border border-border bg-muted/30 p-1.5 md:grid-cols-[88px_100px_1fr_110px_auto_32px]"
                            >
                              <select
                                aria-label="GPIO"
                                title="Номер вывода микроконтроллера"
                                value={pin.gpio}
                                onChange={(e) => updatePin(idx, { gpio: Number(e.target.value) })}
                                className={FIELD_CLASS}
                              >
                                {chipPins.map((cp) => (
                                  <option key={cp.gpio} value={cp.gpio}>
                                    GPIO{cp.gpio}
                                  </option>
                                ))}
                                {!chipPin && <option value={pin.gpio}>GPIO{pin.gpio}</option>}
                              </select>
                              <input
                                title="Подпись вывода на плате (например IN1, RL1, RS485 RX)"
                                value={pin.name}
                                onChange={(e) => updatePin(idx, { name: e.target.value })}
                                placeholder="Имя (IN1)"
                                className={FIELD_CLASS}
                              />
                              <input
                                title="Подробное описание вывода для редактора"
                                value={pin.note}
                                onChange={(e) => updatePin(idx, { note: e.target.value })}
                                placeholder="Примечание"
                                className={FIELD_CLASS}
                              />
                              <input
                                title="Если вывод уже занят на плате, укажите чем — при использовании в схеме появится предупреждение"
                                value={pin.busy ?? ""}
                                onChange={(e) => updatePin(idx, { busy: e.target.value || null })}
                                placeholder="Занят"
                                className={FIELD_CLASS}
                              />
                              <div className="flex flex-wrap gap-1">
                                {FN_LABELS.filter((f) => supported.includes(f.fn)).map((f) => {
                                  const on = active.includes(f.fn);
                                  return (
                                    <button
                                      key={f.fn}
                                      type="button"
                                      title="Разрешить или запретить использование вывода в этом режиме"
                                      aria-pressed={on}
                                      onClick={() => toggleFn(idx, f.fn, supported)}
                                      className={cn(
                                        "h-7 rounded px-1.5 text-[11px] font-medium transition-colors",
                                        on
                                          ? "bg-primary text-primary-foreground"
                                          : "bg-muted text-muted-foreground hover:text-foreground",
                                      )}
                                    >
                                      {f.label}
                                    </button>
                                  );
                                })}
                              </div>
                              <Button
                                type="button"
                                variant="ghost"
                                size="icon"
                                aria-label="Удалить вывод"
                                onClick={() => setDef({ ...def, pin: pins.filter((_, i) => i !== idx) })}
                                className="h-8 w-8 text-muted-foreground hover:text-destructive"
                              >
                                <Trash2 className="size-3.5" />
                              </Button>
                            </div>
                          );
                        })}
                      </div>
                    )}
                  </TabsContent>

                  <TabsContent value="devices" className="mt-0 flex flex-col gap-2">
                    {devices.length === 0 ? (
                      <p className="rounded-md border border-dashed border-border p-3 text-xs text-muted-foreground">
                        Распаянная на плате периферия не задана (блоки расширителей и реле можно описать в `board.toml`
                        или скопировать из готовой платы через «Создать на основе»).
                      </p>
                    ) : (
                      <div className="flex flex-col gap-1.5">
                        {devices.map((dev, idx) => (
                          <div
                            key={`${dev.id}-${idx}`}
                            className="flex items-center justify-between gap-2 rounded-md border border-border bg-muted/30 px-3 py-2 text-xs"
                          >
                            <div className="min-w-0">
                              <div className="font-medium text-foreground">
                                {dev.name} <span className="text-muted-foreground">({dev.id} · {dev.kind})</span>
                              </div>
                              {dev.channels && dev.channels.length > 0 && (
                                <div className="truncate text-muted-foreground">
                                  Каналы: {dev.channels.join(", ")}
                                </div>
                              )}
                            </div>
                            <Button
                              type="button"
                              variant="ghost"
                              size="icon"
                              aria-label="Удалить устройство"
                              onClick={() =>
                                setDef({ ...def, device: devices.filter((_, i) => i !== idx) })
                              }
                              className="h-7 w-7 text-muted-foreground hover:text-destructive"
                            >
                              <Trash2 className="size-3.5" />
                            </Button>
                          </div>
                        ))}
                      </div>
                    )}
                  </TabsContent>

                  <TabsContent value="docs" className="mt-0 flex flex-col gap-2">
                    <span className="text-xs text-muted-foreground">
                      Справка по плате в формате Markdown (сохраняется в `docs.md` рядом с `board.toml`):
                    </span>
                    <textarea
                      title="Описание платы в формате Markdown"
                      value={docs}
                      onChange={(e) => setDocs(e.target.value)}
                      rows={10}
                      placeholder="# Моя плата&#10;Назначение выводов, питание, перемычки…"
                      className="w-full rounded-md border border-input bg-background p-2.5 text-sm text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring"
                    />
                  </TabsContent>
                </div>
              </Tabs>

              {/* Нижняя панель как в egui */}
              <div className="flex flex-col gap-2 border-t border-border pt-2.5">
                {(error || validationProblem) && (
                  <p className="text-xs text-destructive">{error ?? validationProblem}</p>
                )}

                <div className="flex flex-wrap items-center gap-2">
                  <Button
                    type="button"
                    disabled={busy || Boolean(validationProblem)}
                    onClick={() => void save()}
                  >
                    Сохранить
                  </Button>
                  <Button type="button" variant="ghost" onClick={onClose}>
                    Отмена
                  </Button>

                  <div ref={basedRef} className="relative">
                    <Button
                      type="button"
                      variant="outline"
                      title="Заполнить выводы и параметры на основе готовой платы FQBN, демо-платы или существующей"
                      onClick={() => setBasedOpen((v) => !v)}
                      className="gap-1"
                    >
                      Создать на основе
                      <ChevronDown className="size-3.5" />
                    </Button>
                    {basedOpen && (
                      <div className="absolute bottom-full left-0 z-30 mb-1.5 max-h-80 w-64 overflow-y-auto rounded-lg border border-border bg-popover p-1 text-popover-foreground shadow-lg">
                        {FQBN_TEMPLATES.map((tpl) => (
                          <button
                            key={tpl.name}
                            type="button"
                            onClick={() => void applyFqbnTemplate(tpl)}
                            className="flex w-full items-center rounded px-2.5 py-1.5 text-left text-xs hover:bg-accent"
                          >
                            {tpl.name}
                          </button>
                        ))}
                        <Separator className="my-1" />
                        <button
                          type="button"
                          onClick={applyDemoBoard}
                          className="flex w-full items-center rounded px-2.5 py-1.5 text-left text-xs font-medium hover:bg-accent"
                        >
                          Демо: 4 входа, 4 реле
                        </button>
                        {userBoards.length > 0 && (
                          <>
                            <Separator className="my-1" />
                            {userBoards.map((ub) => (
                              <button
                                key={ub.id}
                                type="button"
                                onClick={() => void applyCopyUserBoard(ub.id)}
                                className="flex w-full items-center rounded px-2.5 py-1.5 text-left text-xs hover:bg-accent"
                              >
                                {ub.name}
                              </button>
                            ))}
                          </>
                        )}
                      </div>
                    )}
                  </div>

                  {!isNew && (
                    <Button
                      type="button"
                      variant="destructive"
                      size="sm"
                      disabled={busy}
                      onClick={() => void remove()}
                      className="ml-auto"
                    >
                      Удалить плату
                    </Button>
                  )}
                </div>

                <div className="truncate text-xs text-muted-foreground" title={folderHint}>
                  Папка: {folderHint}
                </div>
              </div>
            </>
          ) : (
            <p className="text-sm text-muted-foreground">{error ?? "Загрузка платы…"}</p>
          )}
        </CardContent>
      </Card>
    </div>
  );
}
