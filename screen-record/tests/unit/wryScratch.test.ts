import path from "node:path";
import { expect, test } from "vitest";
import { wryScratchParent } from "../wry/scratch";

test("Wry profiles reuse the managed test root even inside nested test runners", () => {
  const temp = path.resolve("Temp");
  const scope = path.join(temp, "screen-goated-toolbox");
  const parent = path.join(scope, "unit-tests");
  for (const inherited of [temp, scope, parent, path.join(parent, "suite", "child")]) {
    expect(wryScratchParent(inherited)).toBe(parent);
  }
  const nested = path.join(parent, "suite", "screen-goated-toolbox", "unit-tests");
  expect(wryScratchParent(nested)).toBe(parent);
  const other = path.join(scope, "unit-tests-other");
  expect(wryScratchParent(other)).toBe(path.join(other, "screen-goated-toolbox", "unit-tests"));
});
