const assert = require("node:assert/strict");
const { test } = require("node:test");
const { createTitleDiagnosticsWriter } = require("./titleDiagnostics.cjs");

test("title diagnostics serialize allowed metadata, rotate in order, and drop invalid input", async () => {
  const files = new Map();
  const fs = {
    mkdir: async () => {},
    stat: async (file) => {
      if (!files.has(file)) throw Object.assign(new Error("not found"), { code: "ENOENT" });
      return { size: Buffer.byteLength(files.get(file)) };
    },
    appendFile: async (file, line) => files.set(file, (files.get(file) || "") + line),
    rename: async (file, backup) => {
      files.set(backup, files.get(file));
      files.delete(file);
    },
  };
  const record = createTitleDiagnosticsWriter(() => "profile", { fs, maxBytes: 410 });
  const batchId = "44fa47e5-ed12-4b38-9117-b4109c14ace1";
  const result = {
    batchId, event: "item-result", state: "failed", reason: "emptyResponse",
    index: 2, active: 1, durationMs: 90, phase: "response", finishReason: "length",
    attempt: 2, maxOutputTokens: 256,
    estimatedInputTokens: 7100, inputTokens: 5500, prepareMs: 15, modelMs: 75,
    hasVisibleText: false, usableTitle: false, title: "private title", prompt: "private conversation",
  };
  assert.deepEqual(await Promise.all([
    record({ batchId, event: "batch-start", total: 5, concurrency: 2 }),
    record({ ...result, batchId: "private conversation" }),
    record({ ...result, reason: "private provider error" }),
    record(result),
  ]), [true, false, false, true]);
  assert.equal(files.size, 2);
  const lines = [...files.values()].map(line => JSON.parse(line));
  assert.deepEqual(lines.map(line => line.event), ["batch-start", "item-result"]);
  assert.equal(lines[1].hasVisibleText, false);
  assert.equal(lines[1].finishReason, "length");
  assert.equal(lines[1].attempt, 2);
  assert.equal(lines[1].maxOutputTokens, 256);
  assert.equal(lines[1].estimatedInputTokens, 7100);
  assert.equal(lines[1].inputTokens, 5500);
  assert.equal(lines[1].prepareMs, 15);
  assert.equal(lines[1].modelMs, 75);
  assert.ok(!JSON.stringify(lines).includes("private"));
  assert.ok(lines.every(line => !Number.isNaN(Date.parse(line.at))));
});

test("filesystem failures are non-fatal", async () => {
  const record = createTitleDiagnosticsWriter(() => "profile", {
    fs: { mkdir: async () => { throw new Error("read-only"); } },
  });
  assert.equal(await record({
    batchId: "44fa47e5-ed12-4b38-9117-b4109c14ace1", event: "batch-start", total: 1, concurrency: 1,
  }), false);
});
