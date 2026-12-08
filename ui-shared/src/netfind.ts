import type { FoundBoard } from "./api";

/** Main text of a search result row: name or address, chip, master version. */
export function foundTitle(f: FoundBoard): string {
  if (f.only_port) return `${f.ip} — порт 4040 открыт`;
  const parts = [f.ip, f.name || f.id, f.chip, f.master && `мастер ${f.master}`];
  return parts.filter(Boolean).join(" · ");
}

/** Key state of a found board: with a key, open without one, or no key (refused). */
export function foundKey(f: FoundBoard): string {
  if (f.only_port) return "";
  if (f.has_key) return "ключ есть";
  return f.open ? "открыто без ключа" : "ключа нет";
}

export const FIND_EMPTY_HINT =
  "Плата не найдена. Проверьте, что плата в той же сети. Если не находится — укажите адрес из списка клиентов роутера или возьмите его по USB.";
