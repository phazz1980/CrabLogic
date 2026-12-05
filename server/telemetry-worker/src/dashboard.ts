// Pure dashboard rendering: stats in, one self-contained HTML page out.

export type Row = [string, number];
export interface Downloads {
  total: number;
  byRelease: Row[];
}
export interface Stats {
  total: number;
  active1: number;
  active7: number;
  active30: number;
  os: Row[];
  osVersions: Row[];
  countries: Row[];
  chips: Row[];
  boards: Row[];
  versions: Row[];
  families: Row[];
  features: Row[];
  errors: Row[];
  downloads: Downloads | null;
}

export function esc(s: unknown): string {
  return String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);
}

/** Sum download_count over all assets, total and per release (GitHub releases API shape). */
export function sumDownloads(releases: any[]): Downloads {
  const byRelease: Row[] = releases.map((r) => [
    String(r.tag_name ?? "?"),
    (r.assets ?? []).reduce((a: number, x: any) => a + (Number(x.download_count) || 0), 0),
  ]);
  return { total: byRelease.reduce((a, r) => a + r[1], 0), byRelease };
}

function card(title: string, value: number | string): string {
  return `<div class="card"><div class="v">${esc(value)}</div><div class="t">${esc(title)}</div></div>`;
}

// Simple SVG bars; the label column is escaped text, bars scale to the max value.
function bars(title: string, rows: Row[]): string {
  if (!rows.length) return `<section><h2>${esc(title)}</h2><p class="n">нет данных</p></section>`;
  const max = Math.max(...rows.map((r) => r[1]), 1);
  const h = 22;
  const body = rows
    .map(([k, n], i) => {
      const w = Math.round((n / max) * 180);
      return `<text x="0" y="${i * h + 15}" class="l">${esc(k)}</text><rect x="150" y="${i * h + 4}" width="${w}" height="14" class="b"/><text x="${156 + w}" y="${i * h + 15}" class="l">${esc(n)}</text>`;
    })
    .join("");
  return `<section><h2>${esc(title)}</h2><svg viewBox="0 0 400 ${rows.length * h}" width="100%" role="img">${body}</svg></section>`;
}

export function renderDashboard(s: Stats): string {
  const dl = s.downloads;
  return `<!doctype html><html lang="ru"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="robots" content="noindex"><title>CrabLogic: статистика</title><style>
:root{color-scheme:light dark;--bg:#fff;--fg:#1b1b1f;--card:#f2f3f7;--bar:#2f6fed}
@media(prefers-color-scheme:dark){:root{--bg:#16171a;--fg:#e6e6ea;--card:#222429;--bar:#6b9bff}}
body{margin:0;padding:16px;background:var(--bg);color:var(--fg);font:14px system-ui,sans-serif}
h1{font-size:20px}h2{font-size:15px;margin:0 0 6px}
.cards{display:flex;flex-wrap:wrap;gap:10px;margin-bottom:16px}
.card{background:var(--card);border-radius:8px;padding:10px 16px;min-width:120px}
.v{font-size:24px;font-weight:600}.t{opacity:.7}
.grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(380px,1fr));gap:14px}
section{background:var(--card);border-radius:8px;padding:12px}
.l{fill:var(--fg);font-size:12px}.b{fill:var(--bar)}.n{opacity:.6;margin:0}
</style></head><body><h1>CrabLogic: анонимная статистика</h1>
<div class="cards">${card("Установок всего", s.total)}${card("Активных за 1 день", s.active1)}${card("Активных за 7 дней", s.active7)}${card("Активных за 30 дней", s.active30)}${card("Скачиваний релизов", dl ? dl.total : "нет данных")}</div>
<div class="grid">${bars("Операционные системы", s.os)}${bars("Версии ОС", s.osVersions)}${bars("Версии программы", s.versions)}${bars("Страны", s.countries)}${bars("Чипы", s.chips)}${bars("Платы", s.boards)}${bars("Семейства блоков", s.families)}${bars("Функции (установок)", s.features)}${bars("Коды ошибок", s.errors)}${bars("Скачивания по версиям", dl ? dl.byRelease : [])}</div>
</body></html>`;
}
