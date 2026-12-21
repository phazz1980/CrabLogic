import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { mockCommand, mockProjectTree, resetMockLogic } from "@crab/shared/logic/mock";
import { DEFAULT_VARIABLE_TYPE, isSelectableVariableType, VARIABLE_TYPES, variablePortTy, variableTypeChoices } from "@crab/shared/logic/tags";
import { parseInit, VariableDialog } from "./VariableDialog";

const sizedTypes = ["int8_t", "uint8_t", "int16_t", "uint16_t", "int32_t", "uint32_t"];
const visible = ["bool", ...sizedTypes, "float", "String"];
const legacy = ["char", "byte", "short", "word", "int", "unsigned int", "long", "unsigned long"];
const render = (variable: Parameters<typeof VariableDialog>[0]["variable"]) =>
  renderToStaticMarkup(<VariableDialog variable={variable} onClose={() => {}} onSaved={async () => {}} />);

describe("variable type picker", () => {
  it("offers only the confirmed types and defaults to int32_t", () => {
    expect(DEFAULT_VARIABLE_TYPE).toBe("int32_t");
    expect(variableTypeChoices(undefined)).toEqual(visible);
    expect(variableTypeChoices("int32_t")).toEqual(visible);
    expect([...visible, ...legacy].sort()).toEqual([...VARIABLE_TYPES].sort());
    const html = render(null);
    expect(html).toMatch(/<option value="int32_t"[^>]*selected=""/);
    for (const type of ["int64_t", "uint64_t", "long long", "unsigned long long", "double"]) {
      expect(variableTypeChoices(type)).not.toContain(type);
      expect(VARIABLE_TYPES).not.toContain(type);
    }
    for (const ty of visible) {
      expect(isSelectableVariableType(ty)).toBe(true);
      const option = html.split('<option value="' + ty + '"')[1]?.split(">")[0];
      expect(option).toContain("color:var(--signal-" + variablePortTy(ty) + ")");
    }
    for (const ty of legacy) {
      expect(isSelectableVariableType(ty)).toBe(false);
      expect(html).not.toContain('<option value="' + ty + '"');
    }
  });

  it.each(legacy)("shows %s as the current legacy type without offering it for selection", (ty) => {
    expect(variableTypeChoices(ty)).toEqual([ty, ...visible]);
    const html = render({ name: "legacy", ty, used: true, init: 4, description: "", retain: true });
    const option = html.split('<option value="' + ty + '"')[1]?.split(">")[0];
    expect(option).toContain('disabled=""');
    expect(option).toContain('selected=""');
    expect(parseInit(ty, "4")).toEqual({ value: 4 });
    expect(variablePortTy(ty)).toBe("int");
    expect(parseInit(ty, "4.25")).toHaveProperty("error");
  });

  it("keeps all stored type names intact in the mock backend", () => {
    resetMockLogic();
    try {
      for (const ty of VARIABLE_TYPES) {
        const value = ty === "bool" ? false : ty === "String" ? "текст" : ty === "float" ? 4.25 : 4;
        const name = `test_variable_picker_${ty}`;
        mockCommand("set_variable", { name, type: ty, init: value, retain: true });
        mockCommand("set_variable", { name, type: ty, init: value, retain: true, description: "edited" });
        expect(mockProjectTree().variables.find((v) => v.name === name)).toMatchObject({
          name, ty, init: value, retain: true, description: "edited",
        });
      }
    } finally {
      resetMockLogic();
    }
  });
});
