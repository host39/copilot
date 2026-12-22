import { expect, test } from "@rstest/core";
import { withoutReferences } from "@web/components/Chat/references";

test("an answer shows no reference, whole or half written", () => {
  const text = "Closes at 80 [[1a2b3c4d:14]]. Oil it[[1a2b3c4d:1, 00000000:2]].";
  expect(withoutReferences(text, false)).toBe("Closes at 80. Oil it.");
  for (const cut of ["[", "[[", "[[1a2b", "[[1a2b3c4d:1", "[[1a2b3c4d:14]"]) {
    expect(withoutReferences(`Closes at 80 ${cut}`, true)).toBe("Closes at 80");
  }
  expect(withoutReferences("let a = b[[0]]; [[wiki]] list[", false)).toBe(
    "let a = b[[0]]; [[wiki]] list["
  );
});
