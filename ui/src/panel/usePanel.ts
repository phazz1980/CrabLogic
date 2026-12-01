import { useEffect, useState } from "react";
import * as api from "@crab/shared/api";
import type { PanelSheet, PanelSheets } from "@crab/shared/api";

export interface PanelData {
  /** The document: format, language, sheet list, error count. */
  info: PanelSheets | null;
  /** The sheet shown; kept until the next one arrives. */
  sheet: PanelSheet | null;
  error: string | null;
}

function errorText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/** Reads the panel document and the sheet at `index` while the panel mode is active. */
export function usePanelData(index: number, active: boolean, revision: number): PanelData {
  const [info, setInfo] = useState<PanelSheets | null>(null);
  const [sheet, setSheet] = useState<PanelSheet | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!active) return;
    let cancelled = false;
    api
      .panelSheets()
      .then((next) => {
        if (!cancelled) setInfo(next);
      })
      .catch((e) => {
        if (!cancelled) setError(errorText(e));
      });
    return () => {
      cancelled = true;
    };
  }, [active, revision]);

  useEffect(() => {
    if (!active) return;
    let cancelled = false;
    api
      .panelSheet(index)
      .then((next) => {
        if (cancelled) return;
        setSheet(next);
        setError(null);
      })
      .catch((e) => {
        if (!cancelled) setError(errorText(e));
      });
    return () => {
      cancelled = true;
    };
  }, [active, index, revision]);

  return { info, sheet, error };
}
