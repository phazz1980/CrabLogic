import { validatePacket, type Fields } from "./validate";
import { renderDashboard, sumDownloads, type Downloads, type Row, type Stats } from "./dashboard";

export interface Env {
  DB: D1Database;
  DASH_TOKEN?: string;
}

const DAILY_LIMIT = 200;
const GH_URL = "https://api.github.com/repos/phazz1980/CrabLogic/releases?per_page=100";
const FEATURE_FLAGS = ["debug", "panel", "ai", "simulator", "ota"];

/** Constant-time string comparison (length is not secret enough to matter here). */
export function safeEqual(a: string, b: string): boolean {
  const x = new TextEncoder().encode(a);
  const y = new TextEncoder().encode(b);
  let d = x.length ^ y.length;
  for (let i = 0; i < Math.max(x.length, y.length); i++) d |= (x[i] ?? 0) ^ (y[i] ?? 0);
  return d === 0;
}

const str = (v: Fields[string] | undefined) => (typeof v === "string" ? v : null);

async function postEvents(req: Request, env: Env): Promise<Response> {
  const body = await req.text();
  const p = validatePacket(body);
  if (typeof p === "string") return new Response(p, { status: 400 });

  const now = Math.floor(Date.now() / 1000);
  const used = await env.DB.prepare("SELECT COUNT(*) AS n FROM events WHERE install_id=?1 AND ts>?2")
    .bind(p.install_id, now - 86400)
    .first<{ n: number }>();
  if ((used?.n ?? 0) + p.events.length > DAILY_LIMIT) return new Response("rate_limited", { status: 429 });

  // Country comes only from the Cloudflare header; the client IP is never read or stored.
  const rawCountry = req.headers.get("cf-ipcountry") ?? "";
  const country = /^[A-Za-z]{2}$/.test(rawCountry) ? rawCountry.toUpperCase() : null;

  // Latest non-null profile fields across the packet.
  const prof: Record<string, string | null> = { version: null, os: null, os_version: null, arch: null, lang: null };
  for (const e of p.events) for (const k of Object.keys(prof)) prof[k] = str(e.data[k]) ?? prof[k];

  const stmts = [
    env.DB.prepare(
      `INSERT INTO installs(install_id,first_seen,last_seen,version,os,os_version,arch,lang,country)
       VALUES(?1,?2,?2,?3,?4,?5,?6,?7,?8)
       ON CONFLICT(install_id) DO UPDATE SET last_seen=?2,
         version=COALESCE(?3,version), os=COALESCE(?4,os), os_version=COALESCE(?5,os_version),
         arch=COALESCE(?6,arch), lang=COALESCE(?7,lang), country=COALESCE(?8,country)`,
    ).bind(p.install_id, now, prof.version, prof.os, prof.os_version, prof.arch, prof.lang, country),
    ...p.events.map((e) =>
      env.DB.prepare("INSERT INTO events(install_id,ts,type,data,country) VALUES(?1,?2,?3,?4,?5)").bind(
        p.install_id, now, e.type, JSON.stringify(e.data), country,
      ),
    ),
  ];
  await env.DB.batch(stmts);
  return new Response(null, { status: 204 });
}

async function rows(env: Env, sql: string): Promise<Row[]> {
  const r = await env.DB.prepare(sql).all<{ k: string | null; n: number }>();
  return r.results.filter((x) => x.k != null).map((x) => [String(x.k), x.n]);
}

async function one(env: Env, sql: string, ...args: unknown[]): Promise<number> {
  return (await env.DB.prepare(sql).bind(...args).first<{ n: number }>())?.n ?? 0;
}

async function downloads(): Promise<Downloads | null> {
  const cache = caches.default;
  const key = new Request(GH_URL);
  try {
    let res = await cache.match(key);
    if (!res) {
      res = await fetch(GH_URL, { headers: { "User-Agent": "crablogic-telemetry", Accept: "application/vnd.github+json" } });
      if (!res.ok) return null;
      const copy = new Response(res.clone().body, { headers: { "Cache-Control": "max-age=3600" } });
      await cache.put(key, copy);
    }
    return sumDownloads((await res.json()) as any[]);
  } catch {
    return null;
  }
}

async function stats(env: Env): Promise<Stats> {
  const now = Math.floor(Date.now() / 1000);
  const act = (d: number) => one(env, "SELECT COUNT(*) AS n FROM installs WHERE last_seen>?1", now - d * 86400);
  const distinctBy = (type: string, field: string) =>
    rows(env, `SELECT json_extract(data,'$.${field}') AS k, COUNT(DISTINCT install_id) AS n FROM events WHERE type='${type}' GROUP BY k ORDER BY n DESC LIMIT 30`);
  const col = (c: string) => rows(env, `SELECT ${c} AS k, COUNT(*) AS n FROM installs GROUP BY k ORDER BY n DESC LIMIT 30`);
  const [total, active1, active7, active30, os, osVersions, countries, versions, chips, boards, families, errors, dl] =
    await Promise.all([
      one(env, "SELECT COUNT(*) AS n FROM installs"),
      act(1), act(7), act(30),
      col("os"), col("os || ' ' || os_version"), col("country"), col("version"),
      distinctBy("board", "chip"), distinctBy("board", "module"),
      rows(env, "SELECT j.value AS k, COUNT(DISTINCT e.install_id) AS n FROM events e, json_each(e.data,'$.families') j WHERE e.type='features' GROUP BY k ORDER BY n DESC LIMIT 30"),
      rows(env, "SELECT json_extract(data,'$.code') AS k, COUNT(*) AS n FROM events WHERE type='error' GROUP BY k ORDER BY n DESC LIMIT 20"),
      downloads(),
    ]);
  const features: Row[] = [];
  for (const f of FEATURE_FLAGS)
    features.push([f, await one(env, `SELECT COUNT(DISTINCT install_id) AS n FROM events WHERE type='features' AND json_extract(data,'$.${f}')=1`)]);
  return { total, active1, active7, active30, os, osVersions, countries, chips, boards, versions, families, features, errors, downloads: dl };
}

async function dashboard(req: Request, env: Env): Promise<Response> {
  const bearer = (req.headers.get("authorization") ?? "").replace(/^Bearer\s+/i, "");
  // The query token keeps the dashboard openable from a browser bookmark (one owner).
  const given = new URL(req.url).searchParams.get("token") ?? bearer;
  if (!env.DASH_TOKEN || !safeEqual(given, env.DASH_TOKEN)) return new Response("forbidden", { status: 403 });
  return new Response(renderDashboard(await stats(env)), {
    headers: { "content-type": "text/html; charset=utf-8", "cache-control": "no-store" },
  });
}

export default {
  // Daily retention: events older than 90 days, installs not seen for 180 days.
  async scheduled(_c: ScheduledController, env: Env): Promise<void> {
    const now = Math.floor(Date.now() / 1000);
    await env.DB.batch([
      env.DB.prepare("DELETE FROM events WHERE ts<?1").bind(now - 90 * 86400),
      env.DB.prepare("DELETE FROM installs WHERE last_seen<?1").bind(now - 180 * 86400),
    ]);
  },
  async fetch(req: Request, env: Env): Promise<Response> {
    const { pathname } = new URL(req.url);
    if (req.method === "POST" && pathname === "/v1/events") return postEvents(req, env);
    if (req.method === "GET" && pathname === "/") return dashboard(req, env);
    return new Response("not found", { status: 404 });
  },
};
