import { describe, expect, it } from "vitest";
import type { SheetItem, SheetOp } from "../api";
import { followedWires, followPoints } from "./followWires";

const line = (points: [number, number][]): SheetOp => ({
  op: "line",
  points,
  width: 1,
  dashed: false,
  rgb: "#000000",
});
const dot = (x: number, y: number): SheetOp => ({ op: "dot", x, y, r: 2, rgb: "#000000" });

describe("followPoints", () => {
  it("moves the whole wire when both ends moved", () => {
    expect(
      followPoints(
        [
          [0, 0],
          [0, 10],
          [20, 10],
        ],
        true,
        true,
        5,
        -3,
      ),
    ).toEqual([
      [5, -3],
      [5, 7],
      [25, 7],
    ]);
  });

  it("moves the start and its vertical neighbour along in x", () => {
    expect(
      followPoints(
        [
          [0, 0],
          [0, 10],
          [20, 10],
          [20, 30],
        ],
        true,
        false,
        4,
        6,
      ),
    ).toEqual([
      [4, 6],
      [4, 10],
      [20, 10],
      [20, 30],
    ]);
  });

  it("moves the end and its horizontal neighbour along in y", () => {
    expect(
      followPoints(
        [
          [0, 0],
          [10, 0],
          [10, 20],
          [30, 20],
        ],
        false,
        true,
        4,
        6,
      ),
    ).toEqual([
      [0, 0],
      [10, 0],
      [10, 26],
      [34, 26],
    ]);
  });

  it("turns a vertical two-point line into a Z when one end moves", () => {
    expect(followPoints([[0, 0], [0, 40]], true, false, 10, 0)).toEqual([
      [10, 0],
      [10, 20],
      [0, 20],
      [0, 40],
    ]);
  });

  it("turns a horizontal two-point line into a Z when the end moves", () => {
    expect(followPoints([[0, 0], [40, 0]], false, true, 0, 10)).toEqual([
      [0, 0],
      [20, 0],
      [20, 10],
      [40, 10],
    ]);
  });

  it("keeps a two-point line straight when the moved end lines up", () => {
    expect(followPoints([[0, 0], [0, 40]], true, false, 0, 10)).toEqual([
      [0, 10],
      [0, 40],
    ]);
  });
});

describe("followedWires", () => {
  const symbol: SheetItem = { kind: "symbol", device: "K1", key: "K1", ops: [], bbox: [0, 0, 10, 10] };

  it("follows a wire whose both ends are in the moved frame", () => {
    const ops = [line([[5, 5], [5, 30], [40, 30], [40, 5]])];
    const wire: SheetItem = { kind: "wire", key: "w", ops: [0], bbox: [0, 0, 40, 30] };
    const res = followedWires([wire], ops, [[0, 0, 10, 10], [35, 0, 10, 10]], 2, 3);
    expect(res[0]).toEqual({ op: "line", points: [[7, 8], [7, 33], [42, 33], [42, 8]], width: 1, dashed: false, rgb: "#000000" });
  });

  it("leaves a wire whose ends are outside the moved frames out of the result", () => {
    const ops = [line([[100, 100], [200, 100]])];
    const wire: SheetItem = { kind: "wire", key: "w", ops: [0], bbox: [100, 100, 100, 0] };
    expect(followedWires([wire], ops, [[0, 0, 10, 10]], 5, 5)).toEqual({});
  });

  it("moves the dot at the moved end with it", () => {
    const ops = [line([[5, 5], [100, 5]]), dot(5, 5), dot(100, 5)];
    const wire: SheetItem = { kind: "wire", key: "w", ops: [0, 1, 2], bbox: [5, 5, 95, 0] };
    const res = followedWires([wire], ops, [[0, 0, 10, 10]], 4, 0);
    expect(res[1]).toEqual({ op: "dot", x: 9, y: 5, r: 2, rgb: "#000000" });
    expect(res[2]).toBeUndefined();
    expect(res[0]).toEqual({ op: "line", points: [[9, 5], [100, 5]], width: 1, dashed: false, rgb: "#000000" });
  });

  it("ignores the symbol items", () => {
    const ops = [line([[5, 5], [100, 5]])];
    expect(followedWires([symbol], ops, [[0, 0, 10, 10]], 4, 0)).toEqual({});
  });
});
