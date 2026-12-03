import { useEffect, useRef, useState, type ChangeEvent } from "react";
import { Plus, RotateCw, Trash2, Upload, X } from "lucide-react";
import * as api from "@crab/shared/api";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import {
  buildSavePayload,
  clampSvgPlace,
  dropPinAt,
  elementFormFromInfo,
  isCellFree,
  MAX_CELLS,
  MIN_COLS,
  MIN_ROWS,
  nearestBorderCell,
  newElementForm,
  placeSvgCentered,
  removePin,
  resizeForm,
  setPowerPhases,
  sideLen,
  turnSvg,
  type ElementFormState,
  type ElementInfo,
  type PinKind,
  type PinSide,
} from "./elementForm";

export interface ElementEditorDialogProps {
  /** Existing element to edit, or null to create a new one. */
  initial: ElementInfo | null;
  onSaved: (id: string) => void;
  onClose: () => void;
}

const CELL_PX = 28;
const MARGIN_PX = 42;

const PIN_KINDS: { kind: PinKind; label: string; color: string }[] = [
  { kind: "common", label: "Общий", color: "#334155" },
  { kind: "power", label: "Питание", color: "#d2463c" },
  { kind: "bus", label: "Шина", color: "#4682dc" },
];

function kindColor(kind: PinKind): string {
  return PIN_KINDS.find((k) => k.kind === kind)?.color ?? "#334155";
}

function pinPoint(cols: number, rows: number, side: PinSide, cell: number): { x: number; y: number } {
  const along = (cell + 0.5) * CELL_PX;
  switch (side) {
    case "top":
      return { x: MARGIN_PX + along, y: MARGIN_PX };
    case "bottom":
      return { x: MARGIN_PX + along, y: MARGIN_PX + rows * CELL_PX };
    case "left":
      return { x: MARGIN_PX, y: MARGIN_PX + along };
    case "right":
      return { x: MARGIN_PX + cols * CELL_PX, y: MARGIN_PX + along };
  }
}

function pinStubEnd(side: PinSide, x: number, y: number): { x2: number; y2: number } {
  const stub = 12;
  switch (side) {
    case "top":
      return { x2: x, y2: y - stub };
    case "bottom":
      return { x2: x, y2: y + stub };
    case "left":
      return { x2: x - stub, y2: y };
    case "right":
      return { x2: x + stub, y2: y };
  }
}

type DragState = { kind: "new"; pinKind: PinKind } | { kind: "move"; index: number } | null;

export function ElementEditorDialog({ initial, onSaved, onClose }: ElementEditorDialogProps) {
  const [form, setForm] = useState<ElementFormState>(() =>
    initial ? elementFormFromInfo(initial) : newElementForm(),
  );
  const [selectedPin, setSelectedPin] = useState<number | null>(null);
  const [activeKind, setActiveKind] = useState<PinKind>("common");
  const [drag, setDrag] = useState<DragState>(null);
  const [hoverSlot, setHoverSlot] = useState<{ side: PinSide; cell: number } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [svgNotes, setSvgNotes] = useState<string[]>([]);
  const [saving, setSaving] = useState(false);

  const svgRef = useRef<SVGSVGElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const pinNameInputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    setForm(initial ? elementFormFromInfo(initial) : newElementForm());
    setSelectedPin(null);
    setError(null);
    setSvgNotes([]);
  }, [initial]);

  const widthPx = MARGIN_PX * 2 + form.cols * CELL_PX;
  const heightPx = MARGIN_PX * 2 + form.rows * CELL_PX;

  function clientToBorderSlot(clientX: number, clientY: number): { side: PinSide; cell: number } | null {
    const svg = svgRef.current;
    if (!svg) return null;
    const rect = svg.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return null;
    const scaleX = widthPx / rect.width;
    const scaleY = heightPx / rect.height;
    const px = (clientX - rect.left) * scaleX;
    const py = (clientY - rect.top) * scaleY;
    const cellX = (px - MARGIN_PX) / CELL_PX;
    const cellY = (py - MARGIN_PX) / CELL_PX;
    return nearestBorderCell(form.cols, form.rows, cellX, cellY);
  }

  function handlePlaceOrMove(side: PinSide, cell: number, dragState: DragState) {
    if (dragState?.kind === "move") {
      const res = dropPinAt(form, side, cell, activeKind, dragState.index);
      if (res.moved) {
        setForm(res.form);
        setSelectedPin(res.selected);
      }
      return;
    }
    const kind = dragState?.kind === "new" ? dragState.pinKind : activeKind;
    const res = dropPinAt(form, side, cell, kind);
    if (res.moved) {
      setForm(res.form);
      setSelectedPin(res.selected);
    }
  }

  async function handleSvgFile(e: ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    try {
      const text = await file.text();
      setForm((prev) => ({
        ...prev,
        svg: text,
        svgAt: prev.svg ? prev.svgAt : placeSvgCentered(prev.cols, prev.rows),
        frameless: prev.svg ? prev.frameless : true,
      }));
      setError(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleSave() {
    setError(null);
    let payload: Record<string, unknown>;
    try {
      payload = buildSavePayload(form);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      return;
    }
    setSaving(true);
    try {
      const res = (await api.runCommand("save_panel_element", payload)) as {
        id?: string;
        svg_notes?: string[];
      };
      if (Array.isArray(res?.svg_notes) && res.svg_notes.length > 0) {
        setSvgNotes(res.svg_notes);
      }
      onSaved(res?.id ?? form.id ?? "");
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  }

  const activePin = selectedPin !== null ? form.pins[selectedPin] ?? null : null;
  const sides: PinSide[] = ["top", "bottom", "left", "right"];
  const hasSvg = form.svg.trim().length > 0;
  const svgDataUrl = hasSvg ? `data:image/svg+xml;charset=utf-8,${encodeURIComponent(form.svg)}` : null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4"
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
        aria-labelledby="element-editor-title"
        className="flex max-h-[92vh] w-full max-w-3xl flex-col"
      >
        <CardHeader className="flex flex-row items-center justify-between px-4 pb-2 pt-3">
          <CardTitle id="element-editor-title" className="text-sm">
            {initial ? "Изменить элемент" : "Новый элемент"}
          </CardTitle>
          <Button type="button" size="icon-sm" variant="ghost" aria-label="Закрыть" onClick={onClose}>
            <X className="size-4" />
          </Button>
        </CardHeader>

        <CardContent className="min-h-0 flex-1 space-y-3 overflow-y-auto px-4 pb-3 pt-1 text-xs">
          {/* Name & designation prefix */}
          <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
            <label className="space-y-1 sm:col-span-2">
              <span className="block text-[11px] font-medium text-muted-foreground">Название</span>
              <input
                type="text"
                value={form.name}
                onChange={(e) => setForm((f) => ({ ...f, name: e.target.value }))}
                placeholder="Например: Терморегулятор"
                className="h-7 w-full rounded border bg-background px-2 text-xs outline-none focus:ring-1 focus:ring-ring"
                autoFocus
              />
            </label>
            <label className="space-y-1">
              <span className="block text-[11px] font-medium text-muted-foreground">Обозначение</span>
              <input
                type="text"
                value={form.prefix}
                onChange={(e) => setForm((f) => ({ ...f, prefix: e.target.value }))}
                placeholder="A"
                className="h-7 w-full rounded border bg-background px-2 text-xs outline-none focus:ring-1 focus:ring-ring"
              />
            </label>
          </div>

          {/* Power connection & phases */}
          <div className="flex flex-wrap items-center gap-3 rounded border bg-background px-2.5 py-1.5">
            <label className="flex items-center gap-1.5 text-xs">
              <input
                type="checkbox"
                checked={form.powerPhases !== null}
                onChange={(e) => {
                  setForm((f) => setPowerPhases(f, e.target.checked ? 1 : null));
                  setSelectedPin(null);
                }}
              />
              <span>Подключение к питанию</span>
            </label>
            {form.powerPhases !== null && (
              <label className="flex items-center gap-1.5 text-xs">
                <span className="text-[11px] text-muted-foreground">Количество фаз</span>
                <select
                  aria-label="Количество фаз"
                  value={form.powerPhases}
                  onChange={(e) => {
                    setForm((f) => setPowerPhases(f, Number(e.target.value)));
                    setSelectedPin(null);
                  }}
                  className="h-6 rounded border bg-background px-1.5 text-xs"
                >
                  <option value={1}>1 фаза (L, N)</option>
                  <option value={2}>2 фазы (L1, L2, N)</option>
                  <option value={3}>3 фазы (L1, L2, L3, N)</option>
                </select>
              </label>
            )}
          </div>

          {/* Grid editor */}
          <div className="rounded border bg-muted/20 p-2.5">
            <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
              <div className="flex flex-wrap items-center gap-1.5">
                <span className="text-[11px] font-medium text-muted-foreground">Выводы:</span>
                {PIN_KINDS.map(({ kind, label, color }) => {
                  const active = activeKind === kind;
                  return (
                    <button
                      key={kind}
                      type="button"
                      draggable
                      onClick={() => setActiveKind(kind)}
                      onDragStart={(e) => {
                        e.dataTransfer.setData("text/plain", kind);
                        setActiveKind(kind);
                        setDrag({ kind: "new", pinKind: kind });
                      }}
                      onDragEnd={() => {
                        setDrag(null);
                        setHoverSlot(null);
                      }}
                      className={`inline-flex cursor-grab items-center gap-1.5 rounded border px-2 py-0.5 text-[11px] transition-colors active:cursor-grabbing ${
                        active ? "bg-accent font-medium ring-1 ring-ring" : "bg-background hover:bg-accent/50"
                      }`}
                      style={{ borderColor: color }}
                    >
                      <span className="size-2 rounded-full" style={{ backgroundColor: color }} />
                      {label}
                    </button>
                  );
                })}
              </div>

              <div className="flex items-center gap-2">
                <label className="flex items-center gap-1 text-[11px]">
                  <span className="text-muted-foreground">Ширина</span>
                  <input
                    type="number"
                    min={MIN_COLS}
                    max={MAX_CELLS}
                    value={form.cols}
                    onChange={(e) => {
                      const v = Number(e.target.value);
                      if (Number.isFinite(v)) {
                        setForm((f) => resizeForm(f, v, f.rows));
                        setSelectedPin(null);
                      }
                    }}
                    className="h-6 w-14 rounded border bg-background px-1.5 text-xs"
                  />
                </label>
                <label className="flex items-center gap-1 text-[11px]">
                  <span className="text-muted-foreground">Высота</span>
                  <input
                    type="number"
                    min={MIN_ROWS}
                    max={MAX_CELLS}
                    value={form.rows}
                    onChange={(e) => {
                      const v = Number(e.target.value);
                      if (Number.isFinite(v)) {
                        setForm((f) => resizeForm(f, f.cols, v));
                        setSelectedPin(null);
                      }
                    }}
                    className="h-6 w-14 rounded border bg-background px-1.5 text-xs"
                  />
                </label>
              </div>
            </div>

            <div className="grid grid-cols-1 gap-3 md:grid-cols-[1fr_220px]">
              {/* Interactive SVG box */}
              <div
                className="flex flex-col items-center justify-center rounded border p-2"
                style={{ backgroundColor: "var(--panel-paper, #ffffff)" }}
              >
                <svg
                  ref={svgRef}
                  viewBox={`0 0 ${widthPx} ${heightPx}`}
                  className="max-h-72 w-full select-none"
                  onDragOver={(e) => {
                    if (!drag) return;
                    e.preventDefault();
                    setHoverSlot(clientToBorderSlot(e.clientX, e.clientY));
                  }}
                  onDragLeave={() => setHoverSlot(null)}
                  onDrop={(e) => {
                    e.preventDefault();
                    const slot = clientToBorderSlot(e.clientX, e.clientY);
                    if (slot) handlePlaceOrMove(slot.side, slot.cell, drag);
                    setDrag(null);
                    setHoverSlot(null);
                  }}
                  onMouseMove={(e) => {
                    if (drag?.kind !== "move") return;
                    setHoverSlot(clientToBorderSlot(e.clientX, e.clientY));
                  }}
                  onMouseUp={(e) => {
                    if (drag?.kind !== "move") return;
                    const slot = clientToBorderSlot(e.clientX, e.clientY);
                    if (slot) handlePlaceOrMove(slot.side, slot.cell, drag);
                    setDrag(null);
                    setHoverSlot(null);
                  }}
                >
                  {/* Inner grid lines */}
                  {Array.from({ length: form.cols - 1 }, (_, i) => (
                    <line
                      key={`v-${i}`}
                      x1={MARGIN_PX + (i + 1) * CELL_PX}
                      y1={MARGIN_PX}
                      x2={MARGIN_PX + (i + 1) * CELL_PX}
                      y2={MARGIN_PX + form.rows * CELL_PX}
                      stroke="var(--border, #e2e8f0)"
                      strokeWidth={1}
                    />
                  ))}
                  {Array.from({ length: form.rows - 1 }, (_, i) => (
                    <line
                      key={`h-${i}`}
                      x1={MARGIN_PX}
                      y1={MARGIN_PX + (i + 1) * CELL_PX}
                      x2={MARGIN_PX + form.cols * CELL_PX}
                      y2={MARGIN_PX + (i + 1) * CELL_PX}
                      stroke="var(--border, #e2e8f0)"
                      strokeWidth={1}
                    />
                  ))}

                  {/* Optional SVG drawing inside box */}
                  {svgDataUrl && (
                    <image
                      href={svgDataUrl}
                      x={MARGIN_PX + form.svgAt.x * CELL_PX}
                      y={MARGIN_PX + form.svgAt.y * CELL_PX}
                      width={form.svgAt.w * CELL_PX}
                      height={form.svgAt.h * CELL_PX}
                      transform={`rotate(${form.svgAt.angle} ${
                        MARGIN_PX + (form.svgAt.x + form.svgAt.w / 2) * CELL_PX
                      } ${MARGIN_PX + (form.svgAt.y + form.svgAt.h / 2) * CELL_PX})`}
                      preserveAspectRatio="none"
                    />
                  )}

                  {/* Box border */}
                  <rect
                    x={MARGIN_PX}
                    y={MARGIN_PX}
                    width={form.cols * CELL_PX}
                    height={form.rows * CELL_PX}
                    fill="none"
                    stroke="var(--panel-ink, #0f172a)"
                    strokeWidth={1.5}
                    strokeDasharray={form.frameless ? "4 3" : undefined}
                  />

                  {/* Free border slots */}
                  {sides.flatMap((side) => {
                    const len = sideLen(form.cols, form.rows, side);
                    return Array.from({ length: len }, (_, cell) => {
                      const movingIdx = drag?.kind === "move" ? drag.index : undefined;
                      const free = isCellFree(form.pins, side, cell, movingIdx);
                      if (!free) return null;
                      const { x, y } = pinPoint(form.cols, form.rows, side, cell);
                      const isHovered = hoverSlot?.side === side && hoverSlot?.cell === cell;
                      return (
                        <circle
                          key={`slot-${side}-${cell}`}
                          cx={x}
                          cy={y}
                          r={isHovered ? 6 : 4}
                          fill={isHovered ? "#16a34a" : "rgba(34, 197, 94, 0.35)"}
                          stroke="#15803d"
                          strokeWidth={1}
                          className="cursor-pointer"
                          onClick={() => handlePlaceOrMove(side, cell, null)}
                        />
                      );
                    });
                  })}

                  {/* Placed pins */}
                  {form.pins.map((pin, idx) => {
                    const { x, y } = pinPoint(form.cols, form.rows, pin.side, pin.cell);
                    const { x2, y2 } = pinStubEnd(pin.side, x, y);
                    const color = kindColor(pin.kind);
                    const isSelected = selectedPin === idx;
                    const textAnchor =
                      pin.side === "left" ? "end" : pin.side === "right" ? "start" : "middle";
                    const tx =
                      pin.side === "left" ? x2 - 4 : pin.side === "right" ? x2 + 4 : x2;
                    const ty =
                      pin.side === "top" ? y2 - 4 : pin.side === "bottom" ? y2 + 11 : y2 + 3;
                    return (
                      <g
                        key={`pin-${idx}`}
                        className="cursor-grab active:cursor-grabbing"
                        onMouseDown={(e) => {
                          e.stopPropagation();
                          setSelectedPin(idx);
                          setDrag({ kind: "move", index: idx });
                        }}
                        onDoubleClick={(e) => {
                          e.stopPropagation();
                          setSelectedPin(idx);
                          setTimeout(() => pinNameInputRef.current?.focus(), 0);
                        }}
                      >
                        <line x1={x} y1={y} x2={x2} y2={y2} stroke={color} strokeWidth={2} />
                        <circle
                          cx={x}
                          cy={y}
                          r={isSelected ? 6 : 4.5}
                          fill={color}
                          stroke={isSelected ? "var(--panel-ink, #0f172a)" : "var(--panel-paper, #ffffff)"}
                          strokeWidth={isSelected ? 2 : 1}
                        />
                        <text
                          x={tx}
                          y={ty}
                          textAnchor={textAnchor}
                          fontSize={10}
                          fontWeight={isSelected ? 700 : 500}
                          fill="var(--panel-ink, #0f172a)"
                        >
                          {pin.name || "·"}
                        </text>
                      </g>
                    );
                  })}
                </svg>
                <span className="mt-1 text-[10px] text-muted-foreground">
                  Нажмите на зелёную точку или перетащите тип вывода на границу; двойной клик по выводу — имя.
                </span>
              </div>

              {/* Right inspector: selected pin + SVG placement */}
              <div className="space-y-3">
                <div className="rounded border bg-background p-2">
                  <div className="mb-1.5 text-[11px] font-medium text-muted-foreground">
                    {activePin ? "Выбранный вывод" : "Вывод не выбран"}
                  </div>
                  {activePin && selectedPin !== null ? (
                    <div className="space-y-1.5">
                      <label className="block space-y-0.5">
                        <span className="text-[10px] text-muted-foreground">Клемма</span>
                        <input
                          ref={pinNameInputRef}
                          type="text"
                          value={activePin.name}
                          onChange={(e) => {
                            const val = e.target.value;
                            setForm((f) => ({
                              ...f,
                              pins: f.pins.map((p, i) => (i === selectedPin ? { ...p, name: val } : p)),
                            }));
                          }}
                          className="h-6 w-full rounded border bg-background px-1.5 text-xs"
                        />
                      </label>
                      <label className="block space-y-0.5">
                        <span className="text-[10px] text-muted-foreground">Подпись группы</span>
                        <input
                          type="text"
                          value={activePin.caption}
                          onChange={(e) => {
                            const val = e.target.value;
                            setForm((f) => ({
                              ...f,
                              pins: f.pins.map((p, i) => (i === selectedPin ? { ...p, caption: val } : p)),
                            }));
                          }}
                          className="h-6 w-full rounded border bg-background px-1.5 text-xs"
                        />
                      </label>
                      <label className="block space-y-0.5">
                        <span className="text-[10px] text-muted-foreground">Тип</span>
                        <select
                          value={activePin.kind}
                          onChange={(e) => {
                            const val = e.target.value as PinKind;
                            setForm((f) => ({
                              ...f,
                              pins: f.pins.map((p, i) => (i === selectedPin ? { ...p, kind: val } : p)),
                            }));
                          }}
                          className="h-6 w-full rounded border bg-background px-1.5 text-xs"
                        >
                          {PIN_KINDS.map((k) => (
                            <option key={k.kind} value={k.kind}>
                              {k.label}
                            </option>
                          ))}
                        </select>
                      </label>
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        className="h-7 w-full text-destructive hover:text-destructive"
                        onClick={() => {
                          setForm((f) => removePin(f, selectedPin));
                          setSelectedPin(null);
                        }}
                      >
                        <Trash2 className="mr-1 size-3" />
                        Убрать вывод
                      </Button>
                    </div>
                  ) : (
                    <p className="text-[11px] text-muted-foreground">
                      Нажмите на вывод на схеме, чтобы изменить его клемму или подпись.
                    </p>
                  )}
                </div>

                {/* SVG drawing controls */}
                <div className="rounded border bg-background p-2 space-y-1.5">
                  <div className="flex items-center justify-between">
                    <span className="text-[11px] font-medium text-muted-foreground">Рисунок SVG</span>
                    <input
                      ref={fileInputRef}
                      type="file"
                      accept=".svg,image/svg+xml"
                      className="hidden"
                      onChange={handleSvgFile}
                    />
                  </div>
                  <div className="flex flex-wrap gap-1">
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      className="h-7 px-2 text-[11px]"
                      onClick={() => fileInputRef.current?.click()}
                    >
                      <Upload className="mr-1 size-3" />
                      {hasSvg ? "Заменить SVG…" : "Загрузить SVG…"}
                    </Button>
                    {hasSvg && (
                      <Button
                        type="button"
                        size="sm"
                        variant="ghost"
                        className="h-7 px-2 text-[11px]"
                        onClick={() => setForm((f) => ({ ...f, svg: "", frameless: false }))}
                      >
                        Убрать
                      </Button>
                    )}
                  </div>
                  {hasSvg && (
                    <div className="space-y-1.5 pt-1">
                      <div className="grid grid-cols-2 gap-1">
                        {(
                          [
                            ["X", "x"],
                            ["Y", "y"],
                            ["Ш", "w"],
                            ["В", "h"],
                          ] as const
                        ).map(([label, key]) => (
                          <label key={key} className="flex items-center justify-between gap-1 text-[10px]">
                            <span className="text-muted-foreground">{label}</span>
                            <input
                              type="number"
                              step={0.1}
                              value={form.svgAt[key]}
                              onChange={(e) => {
                                const v = Number(e.target.value);
                                if (!Number.isFinite(v)) return;
                                setForm((f) => ({
                                  ...f,
                                  svgAt: clampSvgPlace(f.cols, f.rows, { ...f.svgAt, [key]: v }),
                                }));
                              }}
                              className="h-6 w-14 rounded border bg-background px-1 text-xs"
                            />
                          </label>
                        ))}
                      </div>
                      <div className="flex items-center justify-between gap-1">
                        <label className="flex items-center gap-1 text-[10px]">
                          <span className="text-muted-foreground">Угол</span>
                          <input
                            type="number"
                            step={15}
                            value={form.svgAt.angle}
                            onChange={(e) => {
                              const v = Number(e.target.value);
                              if (!Number.isFinite(v)) return;
                              setForm((f) => ({
                                ...f,
                                svgAt: { ...f.svgAt, angle: ((v % 360) + 360) % 360 },
                              }));
                            }}
                            className="h-6 w-14 rounded border bg-background px-1 text-xs"
                          />
                        </label>
                        <Button
                          type="button"
                          size="sm"
                          variant="outline"
                          className="h-6 px-2 text-[11px]"
                          title="Повернуть на 90°"
                          onClick={() => setForm((f) => ({ ...f, svgAt: turnSvg(f.svgAt) }))}
                        >
                          <RotateCw className="mr-1 size-3" />
                          90°
                        </Button>
                      </div>
                      <label className="flex items-center gap-1.5 text-[11px]">
                        <input
                          type="checkbox"
                          checked={form.frameless}
                          onChange={(e) => setForm((f) => ({ ...f, frameless: e.target.checked }))}
                        />
                        Без рамки
                      </label>
                    </div>
                  )}
                </div>
              </div>
            </div>
          </div>

          {/* Data fields */}
          <div className="rounded border bg-background p-2 space-y-1.5">
            <div className="flex items-center justify-between">
              <span className="text-[11px] font-medium text-muted-foreground">Поля данных</span>
              <Button
                type="button"
                size="sm"
                variant="outline"
                className="h-6 px-2 text-[11px]"
                onClick={() =>
                  setForm((f) => ({ ...f, fields: [...f.fields, { name: "", caption: "" }] }))
                }
              >
                <Plus className="mr-1 size-3" />
                Добавить поле
              </Button>
            </div>
            {form.fields.length === 0 ? (
              <p className="text-[11px] text-muted-foreground">Нет дополнительных полей.</p>
            ) : (
              <div className="space-y-1">
                {form.fields.map((field, idx) => (
                  <div key={idx} className="flex items-center gap-1.5">
                    <input
                      type="text"
                      value={field.name}
                      placeholder="Ключ (напр. article)"
                      onChange={(e) => {
                        const val = e.target.value;
                        setForm((f) => ({
                          ...f,
                          fields: f.fields.map((item, i) => (i === idx ? { ...item, name: val } : item)),
                        }));
                      }}
                      className="h-6 flex-1 rounded border bg-background px-1.5 text-xs"
                    />
                    <input
                      type="text"
                      value={field.caption}
                      placeholder="Подпись (напр. Артикул)"
                      onChange={(e) => {
                        const val = e.target.value;
                        setForm((f) => ({
                          ...f,
                          fields: f.fields.map((item, i) => (i === idx ? { ...item, caption: val } : item)),
                        }));
                      }}
                      className="h-6 flex-1 rounded border bg-background px-1.5 text-xs"
                    />
                    <Button
                      type="button"
                      size="icon-sm"
                      variant="ghost"
                      className="size-6"
                      aria-label="Удалить поле"
                      onClick={() =>
                        setForm((f) => ({ ...f, fields: f.fields.filter((_, i) => i !== idx) }))
                      }
                    >
                      <X className="size-3" />
                    </Button>
                  </div>
                ))}
              </div>
            )}
          </div>

          {svgNotes.length > 0 && (
            <div className="rounded border border-amber-500/40 bg-amber-500/10 px-2.5 py-1.5 text-[11px] text-amber-800">
              {svgNotes.join("; ")}
            </div>
          )}

          {error && (
            <div role="alert" className="rounded border border-destructive/40 bg-destructive/10 px-2.5 py-1.5 text-[11px] text-destructive">
              {error}
            </div>
          )}
        </CardContent>

        <div className="flex justify-end gap-2 border-t px-4 pb-3 pt-2">
          <Button type="button" size="sm" variant="outline" onClick={onClose} disabled={saving}>
            Отмена
          </Button>
          <Button type="button" size="sm" onClick={handleSave} disabled={saving}>
            {saving ? "Сохранение…" : "Сохранить"}
          </Button>
        </div>
      </Card>
    </div>
  );
}
