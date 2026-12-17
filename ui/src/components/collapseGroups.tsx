import { createContext, useContext, useMemo, useState, useSyncExternalStore, type ReactNode } from "react";
import type { Mode } from "@/components/NavRail";

/** One editor project. Only differences from each section's default need to be stored. */
export function createSidebarSections() {
  const values = new Map<string, boolean>();
  const listeners = new Set<() => void>();
  const changed = () => listeners.forEach((listen) => listen());
  return {
    read: (key: string) => values.get(key),
    toggle(key: string, defaultOpen: boolean) {
      if (values.has(key)) values.delete(key);
      else values.set(key, !defaultOpen);
      changed();
    },
    collapseLeft() {
      let updated = false;
      for (const key of values.keys()) {
        if (key.startsWith("left/")) {
          values.delete(key);
          updated = true;
        }
      }
      if (updated) changed();
    },
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
  };
}
export type SidebarSections = ReturnType<typeof createSidebarSections>;

type Scope = {
  store: SidebarSections;
  path: string;
  startClosed: boolean;
};

const ScopeContext = createContext<Scope | null>(null);
const noSubscribe = () => () => {};
const childPath = (path: string, id: string) => path + encodeURIComponent(id) + "/";

/** Left and right, and each mode within them, have independent section identities. */
export function SidebarSectionScope({ store, side, mode, children }: {
  store: SidebarSections;
  side: "left" | "right";
  mode: Mode;
  children: ReactNode;
}) {
  const scope = useMemo(() => ({ store, path: side + "/" + mode + "/", startClosed: side === "left" }), [store, side, mode]);
  return <ScopeContext.Provider value={scope}>{children}</ScopeContext.Provider>;
}

/** Children keep their own state if their parent is temporarily folded or unmounted. */
export function NestedSidebarSections({ id, children }: { id: string; children: ReactNode }) {
  const scope = useContext(ScopeContext);
  const next = useMemo(() => scope && ({ ...scope, path: childPath(scope.path, id) }), [scope, id]);
  return <ScopeContext.Provider value={next}>{children}</ScopeContext.Provider>;
}

export function useFoldedGroup(defaultOpen: boolean, id: string) {
  const scope = useContext(ScopeContext);
  const [local, setLocal] = useState(defaultOpen);
  const key = scope ? childPath(scope.path, id) : "";
  const initialOpen = defaultOpen && !scope?.startClosed;
  const read = () => scope ? scope.store.read(key) ?? initialOpen : local;
  const open = useSyncExternalStore(scope?.store.subscribe ?? noSubscribe, read, read);
  return {
    open,
    toggle: () => {
      if (scope) scope.store.toggle(key, initialOpen);
      else setLocal((value) => !value);
    },
  };
}
