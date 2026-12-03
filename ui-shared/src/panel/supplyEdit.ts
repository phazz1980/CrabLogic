import type { PanelHit, PanelLayoutEdit } from "../api";

/** A menu entry for a supply line: `ask` opens a sheet-number dialog first, then `edit(to)` is sent. */
export interface SupplyAction {
  label: string;
  ask: boolean;
  edit: (to: number | null) => PanelLayoutEdit;
}

/** Menu entries that carry a supply line (or its device row) on to another sheet; none for other hits. */
export function supplyActions(hit: PanelHit): SupplyAction[] {
  switch (hit.what) {
    case "bus":
    case "bus_end": {
      const { index, k } = hit;
      return [
        { label: "Продлить линию питания до листа…", ask: true, edit: (to) => ({ kind: "bus_to", index, k, to }) },
        { label: "Все линии этого листа…", ask: true, edit: (to) => ({ kind: "bus_to", index, k: null, to }) },
        { label: "Убрать перенос", ask: false, edit: () => ({ kind: "bus_to", index, k, to: 0 }) },
        { label: "Убрать перенос всех линий листа", ask: false, edit: () => ({ kind: "bus_to", index, k: null, to: 0 }) },
        { label: "Перенос автоматически", ask: false, edit: () => ({ kind: "bus_to", index, k, to: null }) },
      ];
    }
    case "line_row": {
      const { device } = hit;
      return [
        { label: "Продлить до листа…", ask: true, edit: (to) => ({ kind: "line_to", device, to }) },
        { label: "Убрать перенос", ask: false, edit: () => ({ kind: "line_to", device, to: 0 }) },
        { label: "Перенос автоматически", ask: false, edit: () => ({ kind: "line_to", device, to: null }) },
      ];
    }
    default:
      return [];
  }
}
