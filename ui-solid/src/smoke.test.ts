import { expect, test } from "vitest";
import { isTauri } from "@crab/shared/api";

test("@crab/shared resolves from ui-solid", () => {
  expect(typeof isTauri).toBe("function");
});
