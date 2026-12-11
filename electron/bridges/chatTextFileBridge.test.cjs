"use strict";

const assert = require("node:assert/strict");
const test = require("node:test");
const { makeSaveChatTextFileHandler } = require("./chatTextFileBridge.cjs");

function fixture(filePath) {
  const calls = [];
  const event = { sender: {}, senderFrame: {} };
  event.sender.mainFrame = event.senderFrame;
  const handler = makeSaveChatTextFileHandler({
    dialog: { showSaveDialog: async (_owner, options) => {
      calls.push(["pick", options]);
      return filePath ? { canceled: false, filePath } : { canceled: true };
    } },
    BrowserWindow: { fromWebContents: () => ({}) },
    writeFile: async (...args) => { calls.push(["write", ...args]); },
  });
  return { event, handler, calls };
}

test("saving requires a fresh native destination choice and never overwrites", async () => {
  const { event, handler, calls } = fixture("D:/out/report.csv");
  assert.deepEqual(await handler(event, { name: "report.csv", content: "a,b\n1,2" }), { status: "saved" });
  assert.equal(calls[0][0], "pick");
  assert.deepEqual(calls[1], ["write", "D:/out/report.csv", "a,b\n1,2", { encoding: "utf8", flag: "wx" }]);
});

test("an existing destination reports a conflict instead of retrying without the exclusive flag", async () => {
  let attempts = 0;
  const event = { sender: {}, senderFrame: {} };
  event.sender.mainFrame = event.senderFrame;
  const handler = makeSaveChatTextFileHandler({
    dialog: { showSaveDialog: async () => ({ filePath: "D:/out/report.csv" }) },
    BrowserWindow: { fromWebContents: () => ({}) },
    writeFile: async () => { attempts++; throw Object.assign(new Error("Exists"), { code: "EEXIST" }); },
  });
  assert.deepEqual(await handler(event, { name: "report.csv", content: "a,b" }), { status: "exists" });
  assert.equal(attempts, 1);
});

test("cancelled, wrong-extension, nested-frame and oversized deliveries cannot write", async () => {
  for (const [filePath, file, subframe, status] of [
    [null, { name: "report.md", content: "reply" }, false, "cancelled"],
    ["D:/out/report.exe", { name: "report.md", content: "reply" }, false, "invalid"],
    ["D:/out/report.md", { name: "report.md", content: "reply" }, true, "invalid"],
    ["D:/out/report.md", { name: "report.md", content: "一".repeat(120000) }, false, "invalid"],
  ]) {
    const { event, handler, calls } = fixture(filePath);
    if (subframe) event.senderFrame = {};
    assert.deepEqual(await handler(event, file), { status });
    assert.equal(calls.some(([kind]) => kind === "write"), false);
  }
});
