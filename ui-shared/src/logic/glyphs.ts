// Icons of the library blocks: a port of `crates/crab-editor/src/blockicon.rs`.
// A block without its own icon gets the icon of its group; an unknown group gets `library`.

export type IconName =
  | "save"
  | "chart"
  | "refresh"
  | "timer"
  | "wifi"
  | "link"
  | "settings"
  | "globe"
  | "cpu"
  | "library";

export type EdgeGlyph = "rising" | "falling" | "pulse" | "square";

/** What stands in the box of a library block. */
export type Glyph =
  | { kind: "text"; text: string }
  | { kind: "not" }
  | { kind: "edge"; edge: EdgeGlyph }
  | { kind: "thermo" }
  | { kind: "screen" }
  | { kind: "icon"; icon: IconName };

/** The glyph of a block without its own icon, and of any kind we do not know. */
export const FALLBACK_GLYPH: Glyph = { kind: "icon", icon: "library" };

const TEXT_BY_KIND: Record<string, string> = {
  and: "&",
  bit_and: "&",
  or: "≥1",
  xor: "=1",
  bit_or: "|",
  bit_xor: "^",
  bit_not: "~",
  bit_read: "bit",
  bit_write: "→bit",
  bits_to_byte: "b→B",
  byte_to_bits: "B→b",
  bytes_to_word: "B→W",
  word_to_bytes: "W→B",
  bytes_to_dword: "B→D",
  dword_to_bytes: "D→B",
  int_to_float: "I→F",
  float_to_int: "F→I",
  num_to_text: "#→T",
  text_to_num: "T→#",
  ip_to_text: "IP",
  text_to_ip: "IP",
  add: "+",
  sub: "−",
  mul: "×",
  div: "÷",
  mod: "%",
  abs: "|x|",
  pow: "xʸ",
  sq: "x²",
  sqrt: "√",
  sin: "sin",
  cos: "cos",
  tan: "tan",
  max: "max",
  min: "min",
  limit: "lim",
  random: "rnd",
  compare: "≶",
  hysteresis: "hys",
  scale: "scl",
  scale_table: "tbl",
  pid: "PID",
  constant: "123",
  rs_trigger: "RS",
  sr_trigger: "SR",
  t_trigger: "T",
  debounce: "db",
  counter: "CTU",
  fast_counter: "CTF",
  frequency: "Hz",
  encoder: "ENC",
  quad_encoder: "ENC",
  timer_on: "TON",
  timer_off: "TOF",
  mux: "MUX",
  dms: "DMX",
  decoder: "DEC",
  switch: "SW",
  bit_change: "Δ",
  number_change: "Δ",
  string_change: "Δ",
  digital_in: "DI",
  digital_out: "DO",
  analog_in: "AI",
  analog_out: "AO",
  pwm_out: "PWM",
  pcf8574_in: "PI",
  pcf8574_out: "PO",
  text_concat: "a+b",
  text_length: "len",
  text_find: "fnd",
  text_substring: "sub",
  text_compare: "a=b",
  text_char: "chr",
  text_add_char: "+c",
  text_const: '"T"',
  modbus_device: "MB",
  modbus_tag: "MB",
  modbus_rtu_master: "MB",
  modbus_rtu_slave: "MB",
  modbus_tcp_master: "MB",
  modbus_tcp_slave: "MB",
  mqtt: "MQ",
  mqtt_publish: "MQ",
  mqtt_subscribe: "MQ",
  sparkplug_node: "SpB",
  sparkplug_metric: "SpB",
  uart_read: "RX",
  uart_send: "TX",
};

const ICON_BY_KIND: Record<string, Glyph> = {
  not: { kind: "not" },
  rising_edge: { kind: "edge", edge: "rising" },
  falling_edge: { kind: "edge", edge: "falling" },
  pulse: { kind: "edge", edge: "pulse" },
  generator: { kind: "edge", edge: "square" },
  ds18b20: { kind: "thermo" },
  dht22: { kind: "thermo" },
  lcd: { kind: "screen" },
  oled: { kind: "screen" },
  menu: { kind: "screen" },
  menu_item: { kind: "screen" },
  flash_store: { kind: "icon", icon: "save" },
  cycle_report: { kind: "icon", icon: "chart" },
  restart: { kind: "icon", icon: "refresh" },
  ntp: { kind: "icon", icon: "timer" },
  wifi: { kind: "icon", icon: "wifi" },
  lora_e220: { kind: "icon", icon: "wifi" },
  lora_centre: { kind: "icon", icon: "wifi" },
  lora_point: { kind: "icon", icon: "wifi" },
  ethernet: { kind: "icon", icon: "link" },
  uart_config: { kind: "icon", icon: "settings" },
};

/** Prefixes of the array and struct blocks: the kind carries the element type. */
const PREFIX_TEXT: [string, string][] = [
  ["array_get", "[i]"],
  ["array_set", "→[i]"],
  ["array_fill", "[≡]"],
  ["array_copy", "[⇒]"],
  ["array_sum", "[Σ]"],
  ["array_min", "[↓]"],
  ["array_max", "[↑]"],
  ["array_find", "[?]"],
  ["array_shift", "[«]"],
  ["array_ring", "[○]"],
  ["array_stack", "[▤]"],
  ["struct_pack", "→{}"],
  ["struct_unpack", "{}→"],
];

const TEXT_BY_GROUP: Record<string, string> = {
  "Базовые элементы": "&",
  Алгебра: "f(x)",
  Математика: "f(x)",
  Сравнение: "≶",
  Триггеры: "RS",
  Таймеры: "T",
  Счётчики: "CT",
  Строки: "abc",
  "Преобразование типов": "→",
  "Операции с битами": "bit",
  "Побитовые операции": "bit",
  Масштабирование: "scl",
  Переключатели: "SW",
  "Входы и выходы": "IO",
  Массивы: "[ ]",
  Структуры: "{ }",
  UART: "TX",
};

const ICON_BY_GROUP: Record<string, Glyph> = {
  Датчики: { kind: "thermo" },
  Дисплеи: { kind: "screen" },
  "Экран дисплея": { kind: "screen" },
  "Веб-интерфейс": { kind: "icon", icon: "globe" },
  Сеть: { kind: "icon", icon: "globe" },
  Радио: { kind: "icon", icon: "wifi" },
  Расширители: { kind: "icon", icon: "cpu" },
};

/** The glyph of the block `kind` from `group` (the group of `block.toml`). */
export function glyphFor(kind: string, group: string): Glyph {
  const text = TEXT_BY_KIND[kind];
  if (text !== undefined) return { kind: "text", text };
  const special = ICON_BY_KIND[kind];
  if (special) return special;
  for (const [prefix, symbol] of PREFIX_TEXT) {
    if (kind.startsWith(prefix)) return { kind: "text", text: symbol };
  }
  if (kind.startsWith("disp_") || kind === "widget_screen") return { kind: "screen" };
  if (kind.startsWith("web_") || kind === "widget_web") return { kind: "icon", icon: "globe" };
  const byGroup = TEXT_BY_GROUP[group];
  if (byGroup !== undefined) return { kind: "text", text: byGroup };
  return ICON_BY_GROUP[group] ?? FALLBACK_GLYPH;
}
