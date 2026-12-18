/** The 19 supported dashboard types and their actual catalogue entries, including decoration. */
export const WEB_WIDGET_BLOCKS = {
  lamp: "web_led",
  button: "web_button",
  number: "web_value",
  setpoint: "web_input",
  select: "web_select",
  trend: "web_chart",
  switch: "web_switch",
  slider: "web_slider",
  gauge: "web_gauge",
  tank: "web_tank",
  text: "web_text",
  text_input: "web_text_input",
  logger: "web_logger",
  label: "web_label",
  clock: "web_clock",
  icon: "web_icon",
  shape: "web_shape",
  image: "web_image",
  net: "web_net",
} as const;
export type WebWidgetType = keyof typeof WEB_WIDGET_BLOCKS;
export const CRAB_ALLOWED_WIDGETS = Object.keys(WEB_WIDGET_BLOCKS) as WebWidgetType[];

/** Reject unknown messages instead of interpreting them as catalogue paths. */
export function widgetHelpType(value: unknown): WebWidgetType | null | undefined {
  if (value === null) return null;
  return typeof value === "string" && Object.hasOwn(WEB_WIDGET_BLOCKS, value)
    ? value as WebWidgetType
    : undefined;
}

const docs = import.meta.glob<string>(["../../../library/web_*/docs.md", "!../../../library/web_ui/docs.md"], { query: "?raw", import: "default", eager: true });
export function webWidgetDocs(kind: string): string | undefined {
  const type = widgetHelpType(kind);
  return type ? docs["../../../library/" + WEB_WIDGET_BLOCKS[type] + "/docs.md"] : undefined;
}
