import assert from "node:assert/strict";
import test from "node:test";

import { resolveTerminalBackgroundImageLayout } from "./terminalBackgroundImageLayout.ts";

test("fill mode keeps the width ratio and crops the height", () => {
  const layout = resolveTerminalBackgroundImageLayout("cover", 0);

  assert.equal(layout.width, "100%");
  assert.equal(layout.height, "auto");
  assert.equal(layout.top, "50%");
  assert.equal(layout.objectFit, undefined);
  assert.equal(layout.objectPosition, "center center");
  assert.equal(layout.transform, "translateY(-50%)");
});

test("fit mode keeps the whole image visible", () => {
  const layout = resolveTerminalBackgroundImageLayout("contain", 0);

  assert.equal(layout.width, "100%");
  assert.equal(layout.height, "100%");
  assert.equal(layout.top, 0);
  assert.equal(layout.objectFit, "contain");
  assert.equal(layout.objectPosition, "center center");
  assert.equal(layout.transform, undefined);
});

test("blur adds a small scale without changing the fill axis", () => {
  const layout = resolveTerminalBackgroundImageLayout("cover", 4);

  assert.equal(layout.width, "100%");
  assert.equal(layout.height, "auto");
  assert.equal(layout.transform, "translateY(-50%) scale(1.04)");
});
