import { SlidersHorizontal } from "lucide-react";
import type { ComponentProps } from "react";

/** The one icon of every settings button: sliders say "parameters" better than a gear. */
export function SettingsIcon(props: ComponentProps<typeof SlidersHorizontal>) {
  return <SlidersHorizontal {...props} />;
}
