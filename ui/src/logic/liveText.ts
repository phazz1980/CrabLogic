import type { SimPort, ViewLink } from "@crab/shared/api";

/** Read-only copies for string sinks, including input-only widgets and variable writes. */
export function linkedTextInputs(links: ViewLink[], ports: Record<string, SimPort>): Map<string, Record<string, SimPort>> {
  const result = new Map<string, Record<string, SimPort>>();
  for (const link of links) {
    const source = ports[link.from];
    const dot = link.to.indexOf(".");
    if (typeof source?.value !== "string" || dot <= 0 || dot === link.to.length - 1) continue;
    const block = link.to.slice(0, dot);
    let inputs = result.get(block);
    if (!inputs) {
      inputs = Object.create(null) as Record<string, SimPort>;
      result.set(block, inputs);
    }
    inputs[link.to.slice(dot + 1)] = { value: source.value };
  }
  return result;
}
