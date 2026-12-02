// Geometry of the logic canvas from the Rust crate `crab-layout`, built to WASM
// (`npm run build:layout-wasm`): the same block sizes, wires and clearances as the check.

export type Point = [number, number];
export type Segment = [Point, Point];

export interface Rect { x: number; y: number; w: number; h: number }
export interface PortPin { name: string; output: boolean; at: Point }
export interface BoxItem { id: string; sheet: number; rect: Rect; ports: PortPin[] }
/// `block.port`, as `crab_core::PortRef` is written.
export type PortRef = string;
export interface Sink { port: PortRef; bend: number | null; broken: boolean }
export interface Net { from: PortRef; sinks: Sink[] }
export interface World { blocks: BoxItem[]; nets: Net[] }

export interface NetPath { net: number; segments: Segment[]; junctions: Point[]; broken: PortRef[] }
export interface Routes { nets: NetPath[] }
export interface Violation {
  kind: "BlockBlock" | "WireBlock" | "WireWire" | "Broken";
  a: string;
  b: string | null;
  at: Point;
}

export interface Layout {
  route(world: World): { routes: Routes; violations: Violation[] };
  freeSpot(world: World, id: string, want: Point): Point;
}

interface Exports {
  memory: WebAssembly.Memory;
  alloc(len: number): number;
  free(ptr: number, len: number): void;
  layout_json(ptr: number, len: number): bigint;
  free_spot_json(ptr: number, len: number): bigint;
}

/// Loads the module: from `bytes` when given (tests), else from the file next to this one.
export async function loadLayout(bytes?: BufferSource): Promise<Layout> {
  const source =
    bytes ?? (await (await fetch(new URL("./crab_layout.wasm", import.meta.url))).arrayBuffer());
  const module = await WebAssembly.compile(source);
  // wasm-bindgen placeholders left by a crab-core dependency: the router never calls them.
  const imports: Record<string, Record<string, () => never>> = {};
  for (const i of WebAssembly.Module.imports(module)) {
    (imports[i.module] ??= {})[i.name] = () => {
      throw new Error(`crab-layout called ${i.module}.${i.name}`);
    };
  }
  const instance = await WebAssembly.instantiate(module, imports);
  const x = instance.exports as unknown as Exports;
  const enc = new TextEncoder();
  const dec = new TextDecoder();

  const call = (fn: (ptr: number, len: number) => bigint, arg: unknown): unknown => {
    const input = enc.encode(JSON.stringify(arg));
    const ptr = x.alloc(input.length);
    new Uint8Array(x.memory.buffer, ptr, input.length).set(input);
    const packed = fn(ptr, input.length);
    x.free(ptr, input.length);
    const outPtr = Number(packed >> 32n);
    const outLen = Number(packed & 0xffffffffn);
    const text = dec.decode(new Uint8Array(x.memory.buffer, outPtr, outLen));
    x.free(outPtr, outLen);
    const answer = JSON.parse(text);
    if (answer && typeof answer === "object" && "error" in answer) {
      throw new Error(`crab-layout: ${answer.error}`);
    }
    return answer;
  };

  return {
    route: (world) => call(x.layout_json, world) as ReturnType<Layout["route"]>,
    freeSpot: (world, id, want) => call(x.free_spot_json, { world, id, want }) as Point,
  };
}
