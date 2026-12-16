import { createContext, useContext, useState } from "react";

/** Project panel groups are closed on mount and on each new collapse request. */
export const CollapseGroupsContext = createContext<number | null>(null);

export function useFoldedGroup(defaultOpen: boolean) {
  const epoch = useContext(CollapseGroupsContext);
  const [selection, setSelection] = useState(() => ({ epoch, open: epoch === null && defaultOpen }));
  const open = selection.epoch === epoch && selection.open;
  return { open, toggle: () => setSelection({ epoch, open: !open }) };
}