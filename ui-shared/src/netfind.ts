import type { FoundBoard } from "./api";

/** Main text of a search result row: name or address, chip, master version. */
export function foundTitle(f: FoundBoard): string {
  if (f.only_port) return `${f.ip} — порт 4040 открыт`;
  const parts = [f.ip, f.name || f.id, f.chip, f.master && `мастер ${f.master}`];
  return parts.filter(Boolean).join(" · ");
}

export function foundKey(f: FoundBoard): string {
  return f.only_port ? "" : f.has_key ? "ключ есть" : "ключа нет";
}

export const FIND_EMPTY_HINT =
  "Плата не найдена. Проверьте, что плата в той же сети. Если не находится — укажите адрес из списка клиентов роутера или возьмите его по USB.";
