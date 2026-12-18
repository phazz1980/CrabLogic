import {
  BarChart3,
  Box,
  Circle,
  Clock,
  Gauge,
  Hash,
  Heading,
  Image,
  LineChart,
  List,
  ListTree,
  MousePointerClick,
  Shapes,
  SlidersHorizontal,
  Star,
  TextCursorInput,
  ToggleRight,
  Type,
  Wifi,
  Container,
  type LucideIcon,
} from "lucide-react";

/** Icons of the page and screen widgets in the editor's panels, by type without `web_` / `disp_`. */
const ICONS: Record<string, LucideIcon> = {
  button: MousePointerClick,
  chart: LineChart,
  clock: Clock,
  gauge: Gauge,
  icon: Star,
  image: Image,
  input: Hash,
  label: Heading,
  led: Circle,
  net: Wifi,
  select: List,
  shape: Shapes,
  slider: SlidersHorizontal,
  switch: ToggleRight,
  tank: Container,
  text: Type,
  text_input: TextCursorInput,
  value: Hash,
  bar: BarChart3,
  string: Type,
  item: List,
  submenu: ListTree,
};

/** The icon of a widget type (`web_slider`, `disp_bar`, a menu key), or a plain box. */
export function widgetIcon(type: string): LucideIcon {
  return ICONS[type.replace(/^(web|disp)_/, "")] ?? Box;
}
