export interface ZigbeeErrorInfo {
  short: string;
  detail: string;
}

const ESP_ERRORS: Record<number, ZigbeeErrorInfo> = {
  [-1]: {
    short: "сбой сети",
    detail: "-1 (ESP_FAIL) — общая ошибка: координатор не ответил, закрыт Permit Join или сбой запуска стека",
  },
  257: {
    short: "нет памяти",
    detail: "257 (0x101, ESP_ERR_NO_MEM) — нехватка оперативной памяти (попробуйте перезагрузить плату или уменьшить схему)",
  },
  258: {
    short: "неверный аргумент",
    detail: "258 (0x102, ESP_ERR_INVALID_ARG) — некорректный аргумент вызова стека Zigbee",
  },
  259: {
    short: "неверное состояние",
    detail: "259 (0x103, ESP_ERR_INVALID_STATE) — стек Zigbee не готов или уже в другом состоянии",
  },
  260: {
    short: "неверный размер",
    detail: "260 (0x104, ESP_ERR_INVALID_SIZE) — некорректный размер данных",
  },
  261: {
    short: "нет разделов ZB",
    detail: "261 (0x105, ESP_ERR_NOT_FOUND) — на плате нет разделов zb_storage/zb_fct; прошейте мастер C6 с Zigbee-таблицей разделов",
  },
  262: {
    short: "не поддерживается",
    detail: "262 (0x106, ESP_ERR_NOT_SUPPORTED) — операция не поддерживается прошивкой",
  },
  263: {
    short: "таймаут",
    detail: "263 (0x107, ESP_ERR_TIMEOUT) — истекло время ожидания ответа координатора",
  },
  264: {
    short: "неверный ответ",
    detail: "264 (0x108, ESP_ERR_INVALID_RESPONSE) — получен некорректный ответ",
  },
  265: {
    short: "ошибка CRC",
    detail: "265 (0x109, ESP_ERR_INVALID_CRC) — ошибка контрольной суммы",
  },
  266: {
    short: "неверная версия",
    detail: "266 (0x10A, ESP_ERR_INVALID_VERSION) — несовместимая версия",
  },
  267: {
    short: "неверный MAC",
    detail: "267 (0x10B, ESP_ERR_INVALID_MAC) — некорректный MAC-адрес",
  },
  268: {
    short: "не завершено",
    detail: "268 (0x10C, ESP_ERR_NOT_FINISHED) — операция ещё не завершена",
  },
  269: {
    short: "запрещено",
    detail: "269 (0x10D, ESP_ERR_NOT_ALLOWED) — операция запрещена",
  },
};

/** Decodes an `esp_err_t` value reported by the `zigbee_join.error` output. */
export function decodeZigbeeError(code: number): ZigbeeErrorInfo | null {
  if (!Number.isInteger(code) || code === 0) return null;
  const known = ESP_ERRORS[code];
  if (known) return known;
  const hex = `0x${(code >>> 0).toString(16).toUpperCase()}`;
  return {
    short: hex,
    detail: `${code} (${hex}) — код ошибки Espressif`,
  };
}
