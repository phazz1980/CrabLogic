import { describe, expect, it } from "vitest";
import { validatePacket } from "./validate";
import { esc, renderDashboard, sumDownloads, type Stats } from "./dashboard";
import { safeEqual } from "./index";

const id = "0123456789abcdef0123456789abcdef";
const pkt = (o: object = {}) => JSON.stringify({ install_id: id, v: 1, events: [{ type: "ping", version: "2.6.0", os: "windows" }], ...o });

describe("validatePacket", () => {
  it("accepts a valid packet", () => {
    const p = validatePacket(
      pkt({ events: [{ type: "features", debug: true, sheets: 3, families: ["ds18b20", "mqtt"] }] }),
    );
    expect(typeof p).toBe("object");
    if (typeof p === "object") expect(p.events[0].data.families).toEqual(["ds18b20", "mqtt"]);
  });
  it("rejects garbage", () => {
    for (const b of ["", "nope", "[]", "null", pkt({ install_id: "x" }), pkt({ v: 2 }), pkt({ events: [] })])
      expect(typeof validatePacket(b)).toBe("string");
  });
  it("rejects big packets", () => {
    expect(validatePacket(pkt({ pad: "a".repeat(9000) }))).toBe("too_large");
    const many = Array.from({ length: 51 }, () => ({ type: "ping" }));
    expect(validatePacket(pkt({ events: many }))).toBe("bad_events");
    expect(validatePacket(pkt({ events: [{ type: "features", families: Array(31).fill("a") }] }))).toBe("bad_array");
  });
  it("rejects unknown type and bad values", () => {
    expect(validatePacket(pkt({ events: [{ type: "hack" }] }))).toBe("bad_type");
    expect(validatePacket(pkt({ events: [{ type: "error", code: "C:\\Users\\me" }] }))).toBe("bad_value");
    expect(validatePacket(pkt({ events: [{ type: "error", code: { a: 1 } }] }))).toBe("bad_value");
    expect(validatePacket(pkt({ events: [{ type: "error", "Bad Key": 1 }] }))).toBe("bad_key");
  });
});

describe("dashboard", () => {
  const s: Stats = {
    total: 5, active1: 1, active7: 2, active30: 3,
    os: [["<script>alert(1)</script>", 4]], osVersions: [], countries: [["RU", 2]], chips: [], boards: [],
    versions: [["2.6.0", 5]], families: [], features: [], errors: [], downloads: null,
  };
  it("escapes values", () => {
    const h = renderDashboard(s);
    expect(h).not.toContain("<script>alert");
    expect(h).toContain("&lt;script&gt;");
    expect(esc(`"'&`)).toBe("&quot;&#39;&amp;");
  });
  it("shows no-data when downloads missing", () => {
    expect(renderDashboard(s)).toContain("нет данных");
  });
  it("sums downloads", () => {
    const d = sumDownloads([
      { tag_name: "v1", assets: [{ download_count: 3 }, { download_count: 4 }] },
      { tag_name: "v2", assets: [] },
    ]);
    expect(d.total).toBe(7);
    expect(d.byRelease[0]).toEqual(["v1", 7]);
  });
  it("compares tokens", () => {
    expect(safeEqual("abc", "abc")).toBe(true);
    expect(safeEqual("abc", "abd")).toBe(false);
    expect(safeEqual("abc", "abcd")).toBe(false);
  });
});
