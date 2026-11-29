import { useEffect, useState } from "react";
import { AutoHidePanel } from "@/components/AutoHidePanel";
import { Card, CardContent } from "@/components/ui/card";
import { TabsContent, TabsList, TabsTrigger, Tabs } from "@/components/ui/tabs";
import type { Mode } from "@/components/NavRail";
import type { PanelSheets } from "@/api";
import { LibraryPanel } from "@/logic/LibraryPanel";
import { WebWidgets } from "@/components/WebWidgets";
import { ScreenPalette } from "@/components/ScreensPanels";
import { PanelProperties } from "@/panel/PanelProperties";
import type { PanelSelection } from "@/panel/selection";

const MAIN_TAB: Record<Mode, { value: string; label: string } | null> = {
  logic: { value: "library", label: "Библиотека" },
  panel: { value: "properties", label: "Свойства" },
  web: { value: "widgets", label: "Виджеты" },
  screens: { value: "palette", label: "Виджеты" },
};

export interface SidePanelProps {
  mode: Mode;
  /** Changes after every edit. */
  revision: number;
  onError: (e: unknown) => void;
  /** Double click on a library block: add it to the current sheet. */
  onAddBlock?: (type: string) => void;
  /** The panel document (format, language, errors), for the panel mode. */
  panelInfo: PanelSheets | null;
  /** The selected element of the panel, or null. */
  panelSelection: PanelSelection;
  /** After a panel edit: the selection to show next (undefined keeps it). */
  onPanelEdited: (next?: PanelSelection) => void;
  /** Docked (true) or collapsed to a strip that opens as an overlay (false). */
  pinned: boolean;
  onPinnedChange: (pinned: boolean) => void;
}

/**
 * Right panel: the block library (logic), the widgets (web), the properties (panel) and, later,
 * the AI assistant. Block settings of the logic open in their own window (double click).
 */
export function SidePanel({
  mode,
  revision,
  onError,
  onAddBlock,
  panelInfo,
  panelSelection,
  onPanelEdited,
  pinned,
  onPinnedChange,
}: SidePanelProps) {
  // The first tab of each view: the block library only in the logic, the widgets in the web view;
  // the panel has its palette on the left and the screens theirs in the constructor.
  const first = MAIN_TAB[mode];
  const [tab, setTab] = useState<string>(first?.value ?? "ai");

  // A new view opens on its own first tab.
  useEffect(() => {
    setTab(first?.value ?? "ai");
  }, [first]);

  return (
    <AutoHidePanel
      side="right"
      title={first?.label ?? "ИИ"}
      width={300}
      pinned={pinned}
      onPinnedChange={onPinnedChange}
    >
      <div className="flex min-h-0 flex-1 flex-col p-3">
        <Tabs value={tab} onValueChange={setTab} className="min-h-0 flex-1">
          <TabsList className="w-full">
            {first && (
              <TabsTrigger value={first.value} className="flex-1">
                {first.label}
              </TabsTrigger>
            )}
            <TabsTrigger value="ai" className="flex-1">
              ИИ
            </TabsTrigger>
          </TabsList>

          {mode === "web" && (
            <TabsContent value="widgets" className="min-h-0 flex-1 overflow-y-auto">
              <WebWidgets revision={revision} />
            </TabsContent>
          )}

          {mode === "screens" && (
            <TabsContent value="palette" className="min-h-0 flex-1 overflow-y-auto">
              <ScreenPalette />
            </TabsContent>
          )}

          {mode === "panel" && (
            <TabsContent value="properties" className="min-h-0 flex-1 overflow-y-auto">
              <PanelProperties
                info={panelInfo}
                selection={panelSelection}
                revision={revision}
                onEdited={onPanelEdited}
                onError={onError}
              />
            </TabsContent>
          )}

          {mode === "logic" && (
            <TabsContent value="library" className="flex min-h-0 flex-1 flex-col">
              <LibraryPanel onAdd={onAddBlock} />
            </TabsContent>
          )}

          <TabsContent value="ai">
            <Card className="shadow-none">
              <CardContent className="text-sm text-muted-foreground">Чат с ИИ-помощником появится позже.</CardContent>
            </Card>
          </TabsContent>
        </Tabs>
      </div>
    </AutoHidePanel>
  );
}
