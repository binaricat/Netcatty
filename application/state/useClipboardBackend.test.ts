import assert from "node:assert/strict";
import test from "node:test";
import { writeClipboardTextWithFallback } from "./useClipboardBackend";

test("writeClipboardTextWithFallback uses Electron main-process bridge even when navigator.clipboard would fail", async () => {
  const bridgeWrites: string[] = [];
  let navCalled = false;

  const ok = await writeClipboardTextWithFallback("selected output", {
    writeBridgeClipboardText: async (text) => {
      bridgeWrites.push(text);
      return true;
    },
    writeNavigatorClipboardText: async () => {
      navCalled = true;
      throw new DOMException("Document is not focused.", "NotAllowedError");
    },
  });

  assert.equal(ok, true);
  assert.deepEqual(bridgeWrites, ["selected output"]);
  assert.equal(navCalled, false);
});

test("writeClipboardTextWithFallback falls back to navigator.clipboard when bridge returns false or throws", async () => {
  const navWrites: string[] = [];

  const afterFalse = await writeClipboardTextWithFallback("first", {
    writeBridgeClipboardText: async () => false,
    writeNavigatorClipboardText: async (text) => {
      navWrites.push(text);
    },
  });
  assert.equal(afterFalse, true);

  const afterThrow = await writeClipboardTextWithFallback("second", {
    writeBridgeClipboardText: async () => {
      throw new Error("IPC unavailable");
    },
    writeNavigatorClipboardText: async (text) => {
      navWrites.push(text);
    },
  });
  assert.equal(afterThrow, true);
  assert.deepEqual(navWrites, ["first", "second"]);
});

test("writeClipboardTextWithFallback supports empty-string clear and returns false without throwing when all writers fail", async () => {
  const bridgeWrites: string[] = [];
  assert.equal(
    await writeClipboardTextWithFallback("", {
      writeBridgeClipboardText: (text) => {
        bridgeWrites.push(text);
        return true;
      },
    }),
    true,
  );
  assert.deepEqual(bridgeWrites, [""]);

  const ok = await writeClipboardTextWithFallback("blocked", {
    writeBridgeClipboardText: async () => false,
    writeNavigatorClipboardText: async () => {
      throw new DOMException("Document is not focused.", "NotAllowedError");
    },
  });
  assert.equal(ok, false);
});
