import { describe, expect, it } from "vitest";
import type { FoundBoard } from "./api";
import { foundKey, foundTitle } from "./netfind";

const board: FoundBoard = {
  ip: "192.168.1.130",
  id: "aabbccddeeff",
  chip: "esp32c3",
  master: "2.2.1",
  hash: null,
  has_key: true,
  open: false,
  name: "",
  only_port: false,
};

describe("netfind", () => {
  it("titles a full answer", () => {
    expect(foundTitle(board)).toBe("192.168.1.130 · aabbccddeeff · esp32c3 · мастер 2.2.1");
    expect(foundKey(board)).toBe("ключ есть");
    expect(foundKey({ ...board, has_key: false })).toBe("ключа нет");
    expect(foundKey({ ...board, has_key: false, open: true })).toBe("открыто без ключа");
  });
  it("titles a port-only answer", () => {
    const p = { ...board, only_port: true };
    expect(foundTitle(p)).toBe("192.168.1.130 — порт 4040 открыт");
    expect(foundKey(p)).toBe("");
  });
});
