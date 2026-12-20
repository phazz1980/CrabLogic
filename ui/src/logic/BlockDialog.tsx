import { useEffect, useRef, useState } from "react";
import * as api from "@crab/shared/api";
import type { ZigbeeDeviceTree } from "@crab/shared/api";
import { Markdown } from "@/components/Markdown";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import type { WriteParam } from "@/debugChanges";
import { DebugParamsPanel } from "@/components/DebugParamsPanel";
import { PropertiesPanel } from "@/logic/PropertiesPanel";

export interface BlockDialogProps {
  debug?: boolean;
  write: WriteParam;
  blockId: string;
  revision: number;
  onEdited: () => Promise<void>;
  onError: (e: unknown) => void;
  onClose: () => void;
  /** The block got a new name: the window follows it. */
  onRenamed: (id: string) => void;
}

/**
 * Settings window of a block (double click on the canvas, «Свойства…» in the tree): parameters on
 * the left, the block's help on the right, as in the egui editor; edits apply at once, «Отмена»
 * puts the opening values back, «Сохранить» just closes.
 */
export function BlockDialog({ debug = false, write, blockId, revision, onEdited, onError, onClose, onRenamed }: BlockDialogProps) {
  const [info, setInfo] = useState<api.BlockInfo>();
  const [docs, setDocs] = useState<string | null>(null);
  const [zbDevices, setZbDevices] = useState<ZigbeeDeviceTree[]>([]);
  const [zbDeviceId, setZbDeviceId] = useState<string>("");
  // Values at opening: «Отмена» puts them back (the edits themselves apply at once).
  const initial = useRef<Record<string, unknown> | null>(null);

  // The help belongs to the block type, so it is read once per block.
  useEffect(() => {
    let cancelled = false;
    setDocs(null);
    setZbDevices([]);
    setZbDeviceId("");
    api.blockInfo(blockId).then(
      (info) => {
        if (cancelled) return;
        setInfo(info);
        initial.current ??= Object.fromEntries(info.params.map((p) => [p.name, p.value]));
        setDocs(info.docs ?? null);
        if (info.kind === "zigbee_on_off" || info.kind === "zigbee_sensor_probe") {
          const cur = info.params.find((p) => p.name === "device")?.value;
          setZbDeviceId(typeof cur === "string" ? cur : "");
          api.projectTree().then(
            (tree) => {
              if (cancelled) return;
              const all = tree.network.zigbee?.devices ?? [];
              const isSwitchDev = (k: string) =>
                k === "light" ||
                k === "plug" ||
                k === "dimmer" ||
                k === "color_light" ||
                k === "plug_meter" ||
                k === "switch" ||
                k === "relay";
              const compatible = all.filter((d) =>
                info.kind === "zigbee_on_off" ? isSwitchDev(d.kind) : !isSwitchDev(d.kind),
              );
              setZbDevices(compatible);
            },
            () => {},
          );
        }
      },
      () => {
        if (debug) onError("Не удалось прочитать свойства блока.");
      },
    );
    return () => {
      cancelled = true;
    };
  }, [blockId, debug, onError]);

  const moveZbDevice = async (deviceId: string) => {
    try {
      await api.busEdit({ action: "zigbee_endpoint_move", block_id: blockId, device_id: deviceId });
      setZbDeviceId(deviceId);
      await onEdited();
    } catch (e) {
      onError(e);
    }
  };

  const rename = async (input: HTMLInputElement) => {
    // Links are written `block.port`: no spaces or dots in a name.
    const name = input.value.trim().replace(/\s+/g, "_");
    if (!name || name === blockId) {
      input.value = blockId;
      return;
    }
    try {
      await api.runCommand("rename_block", { id: blockId, new_id: name });
      onRenamed(name);
      await onEdited();
    } catch (e) {
      input.value = blockId;
      onError(e);
    }
  };

  const cancel = async () => {
    try {
      const was = initial.current;
      if (was) {
        const now = await api.blockInfo(blockId);
        const changed = Object.fromEntries(
          now.params.filter((p) => p.name in was && JSON.stringify(p.value) !== JSON.stringify(was[p.name])).map((p) => [p.name, was[p.name]]),
        );
        if (Object.keys(changed).length > 0) {
          await api.runCommand("set_params", { id: blockId, params: changed });
          await onEdited();
        }
      }
    } catch (e) {
      onError(e);
    }
    onClose();
  };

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
        aria-labelledby="block-dialog-title"
        className={`flex max-h-full w-full flex-col ${docs ? "max-w-5xl" : "max-w-lg"}`}
      >
        <CardHeader className="px-4 pb-2 pt-3">
          <CardTitle id="block-dialog-title" className="text-sm">
            Свойства блока {blockId}{debug && " · Отладка"}
          </CardTitle>
          <label className="flex items-center gap-2 text-xs">
            <span className="text-muted-foreground">Имя</span>
            <input
              key={blockId}
              disabled={debug}
              defaultValue={blockId}
              onBlur={(e) => void rename(e.currentTarget)}
              onKeyDown={(e) => {
                if (e.key === "Enter") e.currentTarget.blur();
              }}
              className="h-7 w-60 rounded-md border border-input bg-background px-2 text-xs outline-none focus-visible:ring-2 focus-visible:ring-ring"
            />
          </label>
        </CardHeader>
        <CardContent className="flex min-h-0 flex-1 flex-col gap-3 px-4 pb-2 pt-0 md:flex-row">
          <div className="min-h-0 overflow-y-auto md:w-[24rem] md:shrink-0">
            {zbDevices.length > 0 && (
              <label className="mb-2 flex flex-col gap-1 border-b border-border pb-2 text-xs">
                <span className="text-muted-foreground">Виртуальное устройство</span>
                <select
                  className="h-7 rounded-md border border-input bg-background px-2 text-xs text-foreground"
                  disabled={debug}
                  value={zbDeviceId}
                  onChange={(e) => void moveZbDevice(e.target.value)}
                >
                  {!zbDeviceId && <option value="" disabled>Выберите устройство</option>}
                  {zbDevices.map((d) => (
                    <option key={d.id} value={d.id}>
                      {d.name} · S{d.slot} ({d.kind_label})
                    </option>
                  ))}
                </select>
              </label>
            )}
            {debug ? (
              <DebugParamsPanel block={blockId} info={info} write={write} />
            ) : (
              <PropertiesPanel blockId={blockId} revision={revision} onEdited={onEdited} onError={onError} />
            )}
          </div>
          {docs && (
            <section
              aria-label="Справка блока"
              className="min-h-0 min-w-0 flex-1 overflow-y-auto border-t pt-2 text-sm md:border-t-0 md:border-l md:pt-0 md:pl-3"
            >
              <Markdown text={docs} />
            </section>
          )}
        </CardContent>
        <div className="flex justify-end gap-2 px-4 pb-3">
          {!debug && (
            <Button type="button" size="sm" variant="outline" onClick={() => void cancel()}>
              Отмена
            </Button>
          )}
          <Button type="button" size="sm" autoFocus onClick={onClose}>
            {debug ? "Закрыть" : "Сохранить"}
          </Button>
        </div>
      </Card>
    </div>
  );
}
