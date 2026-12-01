import { createContext, type MouseEvent } from "react";
import type { ViewPort } from "@crab/shared/api";

/** Right click on a port: the canvas opens its menu (constant, inversion). */
export type PortMenuFn = (e: MouseEvent, block: string, port: ViewPort, side: "in" | "out") => void;

/** Provided by the canvas; kept out of component files so hot reload keeps one context. */
export const PortMenuContext = createContext<PortMenuFn>(() => {});
