import { describe, expect, it } from "vitest";
import * as api from "@/api";
import {
  buildCreateArgs,
  effectiveFqbn,
  initialForm,
  validateForm,
  type NewProjectForm,
} from "@/newproject";

async function loadOptions() {
  return api.newProjectOptions();
}

describe("new project form", () => {
  it("default fields give ESP32 args without a name", async () => {
    const options = await loadOptions();
    const form = initialForm(options);
    const args = buildCreateArgs(form, options);
    expect(args.fqbn).toBe("esp32:esp32:esp32");
    expect(args.name).toBeUndefined();
    expect(args.folder).toBe(options.folder);
    expect(args.board).toBeUndefined();
    expect(args.host).toBeUndefined();
    expect(args.password).toBeUndefined();
    expect(validateForm(form)).toBeNull();
  });

  it("choosing a board sets the controller fqbn", async () => {
    const options = await loadOptions();
    const form: NewProjectForm = { ...initialForm(options), board: "esp32c3_supermini" };
    expect(effectiveFqbn(form, options)).toBe("esp32:esp32:esp32c3");
    expect(buildCreateArgs(form, options).fqbn).toBe("esp32:esp32:esp32c3");
    expect(buildCreateArgs(form, options).board).toBe("esp32c3_supermini");
  });

  it("network without a password is invalid, with a password it passes", async () => {
    const options = await loadOptions();
    const base = { ...initialForm(options), link: "network" as const, host: "192.168.1.50" };
    expect(validateForm(base)).toBe("Для заливки по сети нужен пароль");
    expect(validateForm({ ...base, password: "secret" })).toBeNull();
    const args = buildCreateArgs({ ...base, password: "secret" }, options);
    expect(args.host).toBe("192.168.1.50");
    expect(args.password).toBe("secret");
  });

  it("network without an address is invalid", async () => {
    const options = await loadOptions();
    const form = { ...initialForm(options), link: "network" as const, password: "x" };
    expect(validateForm(form)).toBe("Укажите адрес платы");
  });

  it("example start passes the example id", async () => {
    const options = await loadOptions();
    const form = { ...initialForm(options), start: "example" as const, example: "greenhouse" };
    expect(buildCreateArgs(form, options).example).toBe("greenhouse");
  });
});

describe("create project (mock)", () => {
  it("a taken name asks first, then creates under the suggested name", async () => {
    const options = await loadOptions();
    const first = await api.createProject({ fqbn: "esp32:esp32:esp32", name: "Насос" });
    expect(first.exists).toBe(true);
    if (!first.exists) return;
    expect(first.suggested.startsWith("Насос ")).toBe(true);

    const second = await api.createProject({
      fqbn: "esp32:esp32:esp32",
      name: "Насос",
      on_exists: "suggested",
    });
    expect(second.exists).toBe(false);
    if (second.exists) return;
    expect(second.name).toBe(first.suggested);
    expect(options.default_name.startsWith("Проект ")).toBe(true);
  });

  it("the default name is used when none is typed", async () => {
    const options = await loadOptions();
    const outcome = await api.createProject({ fqbn: "esp32:esp32:esp32" });
    expect(outcome.exists).toBe(false);
    if (outcome.exists) return;
    expect(outcome.name).toBe(options.default_name);
  });
});
