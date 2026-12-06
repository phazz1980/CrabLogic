import { Settings } from "lucide-react";
import type { ComponentProps } from "react";

/** The one icon of every settings button: a gear. */
export function SettingsIcon(props: ComponentProps<typeof Settings>) {
  return <Settings {...props} />;
}
