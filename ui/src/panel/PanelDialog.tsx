import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import type { PanelSheets, SheetItem } from "@crab/shared/api";
import { PanelProperties } from "@/panel/PanelProperties";
import type { PanelSelection } from "@crab/shared/panel/selection";

export interface PanelDialogProps {
  info: PanelSheets | null;
  selection: PanelSelection;
  revision: number;
  onEdited: (next?: PanelSelection) => void;
  onError: (e: unknown) => void;
  onClose: () => void;
  /** The items of the sheet shown (labels keep their turn and size there). */
  sheetItems?: SheetItem[];
}

/** The title of the window: what it shows settings of. */
function titleOf(selection: PanelSelection): string {
  if (!selection) return "Свойства схемы";
  switch (selection.kind) {
    case "device":
      return `Свойства элемента ${selection.id}`;
    case "text":
      return "Свойства надписи";
    case "wire":
      return "Свойства провода";
    case "label":
      return "Свойства надписи";
    case "point":
      return "Точка излома провода";
  }
}

/**
 * Settings window of the panel (double click on an element, «Свойства» in its menu): the selected
 * device, text or wire, or the schema itself; edits apply at once, as in `PanelProperties`.
 */
export function PanelDialog({ info, selection, revision, onEdited, onError, onClose, sheetItems }: PanelDialogProps) {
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
      <Card role="dialog" aria-modal="true" aria-labelledby="panel-dialog-title" className="flex max-h-full w-full max-w-md flex-col">
        <CardHeader className="px-4 pb-2 pt-3">
          <CardTitle id="panel-dialog-title" className="text-sm">
            {titleOf(selection)}
          </CardTitle>
        </CardHeader>
        <CardContent className="min-h-0 flex-1 overflow-y-auto px-4 pb-2 pt-0">
          <PanelProperties
            info={info}
            selection={selection}
            revision={revision}
            onEdited={onEdited}
            onError={onError}
            sheetItems={sheetItems}
          />
        </CardContent>
        <div className="flex justify-end px-4 pb-3">
          <Button type="button" size="sm" autoFocus onClick={onClose}>
            Закрыть
          </Button>
        </div>
      </Card>
    </div>
  );
}
