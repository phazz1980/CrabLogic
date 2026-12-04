import { describe, expect, it } from "vitest";
import { isWrongPassword, needsPassword } from "./pullPassword";

describe("pull password errors", () => {
  it("asks for a password when the copy is encrypted", () => {
    expect(needsPassword("Проект на плате зашифрован: укажите --password")).toBe(true);
    expect(needsPassword(new Error("Проект на плате зашифрован: укажите --password"))).toBe(true);
  });

  it("asks for a password on a network link without one", () => {
    expect(needsPassword("Для сетевого подключения нужен пароль")).toBe(true);
  });

  it("does not ask for a password on other errors", () => {
    expect(needsPassword("Порт COM5 занят")).toBe(false);
    expect(needsPassword(new Error("Плата не отвечает"))).toBe(false);
  });

  it("recognises a refused password", () => {
    expect(isWrongPassword("Проект не открыт: неверный пароль")).toBe(true);
    expect(isWrongPassword("Порт COM5 занят")).toBe(false);
  });
});
