import { useCallback, useEffect, useState } from "react";
import { applyTheme, loadThemeChoice, saveThemeChoice, type ThemeChoice } from "@crab/shared/theme/apply";

export interface ThemeControls extends ThemeChoice {
  toggleDark: () => void;
  setSeed: (seed: number) => void;
}

/** Keeps the theme in React state, applies it to the document and remembers it. */
export function useTheme(): ThemeControls {
  const [choice, setChoice] = useState<ThemeChoice>(() => loadThemeChoice());

  useEffect(() => {
    applyTheme(choice);
    saveThemeChoice(choice);
  }, [choice]);

  const toggleDark = useCallback(() => {
    setChoice((c) => ({ ...c, dark: !c.dark }));
  }, []);

  const setSeed = useCallback((seed: number) => {
    setChoice((c) => ({ ...c, seed }));
  }, []);

  return { ...choice, toggleDark, setSeed };
}
