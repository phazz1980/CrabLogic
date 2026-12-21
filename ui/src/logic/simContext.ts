import { createContext } from "react";

/** Sets a hand-set output of the simulation, by its `block.port` key. */
export type SimSetFn = (port: string, value: boolean | number | string | null) => void;

/**
 * Provided by the canvas: the setter of the simulation values shown on the blocks. Kept out of the
 * component files, so hot reload keeps the provider and the readers on the same context.
 */
export const SimSetContext = createContext<SimSetFn>(() => {});
