import test from "node:test";
import assert from "node:assert/strict";

import { isUserTakeoverData, isUserTakeoverKey, runTerminalKeySend, type TerminalKeySendTarget } from "./terminalKeySend";

function target(overrides: Partial<TerminalKeySendTarget> = {}) {
  const writes: string[] = [];
  const pauses: number[] = [];
  const t: TerminalKeySendTarget = {
    sessionId: "s-1",
    isConnected: () => true,
    isPreempted: () => false,
    isCancelled: () => false,
    applicationCursorKeys: () => false,
    writeKey: (input) => { writes.push(input.data); return true; },
    writeInterrupt: () => { writes.push("<interrupt>"); return true; },
    pause: async (ms) => { pauses.push(ms); },
    ...overrides,
  };
  return { t, writes, pauses };
}

const send = (actions: unknown, t: TerminalKeySendTarget, keyDelayMs?: number) => runTerminalKeySend({ actions, keyDelayMs }, t);

test("sends actions in order, Ctrl+C through the interrupt path, and returns the echo", async () => {
  const { t, writes, pauses } = target();
  const result = await send([{ type: "type", text: "y" }, { type: "wait", ms: 300 }, { type: "key", key: "Enter" }, { type: "key", key: "Ctrl+C" }], t);
  assert.deepEqual(result, { ok: true, sent: 3, echo: '"y" wait300ms Enter Ctrl+C' });
  assert.deepEqual(writes, ["y", "\r", "<interrupt>"]);
  assert.deepEqual(pauses, [300]);
});

test("keys carry their key description and typed text is marked, for keyboard protocols", async () => {
  const inputs: unknown[] = [];
  let interruptEvent: unknown;
  const { t } = target({
    writeKey: (input) => { inputs.push(input); return true; },
    writeInterrupt: (keyEvent) => { interruptEvent = keyEvent; return true; },
  });
  await send([{ type: "type", text: "hi" }, { type: "key", key: "Esc" }, { type: "key", key: "Ctrl+C" }], t);
  const none = { ctrlKey: false, altKey: false, shiftKey: false, metaKey: false };
  assert.deepEqual(inputs, [
    { data: "hi", text: true },
    { data: "\x1b", keyEvent: { ...none, key: "Escape" } },
  ]);
  assert.deepEqual(interruptEvent, { ...none, key: "c", ctrlKey: true });
});

test("an invalid call or a disconnected terminal sends nothing", async () => {
  const bad = target();
  const invalid = await send([{ type: "type", text: "y" }, { type: "key", key: "NotAKey" }], bad.t);
  assert.equal(invalid.ok, false);
  assert.equal((invalid as { code?: string }).code, "INVALID_ACTIONS");
  assert.deepEqual(bad.writes, []);

  const offline = target({ isConnected: () => false });
  const disconnected = await send([{ type: "key", key: "q" }], offline.t);
  assert.equal((disconnected as { code?: string }).code, "SESSION_DISCONNECTED");
  assert.deepEqual(offline.writes, []);
});

test("the user taking over stops the remaining keys and reports how many were sent", async () => {
  let preempted = false;
  const { t, writes } = target({
    isPreempted: () => preempted,
    pause: async () => { preempted = true; }, // the user presses a key during the wait
  });
  const result = await send([{ type: "type", text: "echo hi" }, { type: "wait", ms: 3000 }, { type: "key", key: "Enter" }], t);
  assert.deepEqual(result, {
    ok: false, code: "USER_PREEMPTED", sent: 1,
    error: "Stopped after 1 key(s): the user typed in the terminal. Check with the user before continuing.",
  });
  assert.deepEqual(writes, ["echo hi"]);
});

test("a takeover or disconnect during a wait ends the call after that wait", async () => {
  let preempted = false;
  const taken = target({ isPreempted: () => preempted, pause: async () => { preempted = true; } });
  const trailing = await send([{ type: "key", key: "q" }, { type: "wait", ms: 3000 }], taken.t);
  assert.equal((trailing as { code?: string }).code, "USER_PREEMPTED", "a trailing wait does not hide the takeover");
  assert.equal((trailing as { sent?: number }).sent, 1);

  let connected = true;
  const paused: number[] = [];
  const dropped = target({ isConnected: () => connected, pause: async (ms) => { paused.push(ms); connected = false; } });
  const waits = await send([{ type: "wait", ms: 3000 }, { type: "wait", ms: 3000 }, { type: "wait", ms: 3000 }], dropped.t);
  assert.equal((waits as { code?: string }).code, "SESSION_DISCONNECTED");
  assert.deepEqual(paused, [3000], "the remaining waits are skipped");
});

test("a disconnect mid-send stops with the sent count", async () => {
  let connected = true;
  const { t, writes } = target({ isConnected: () => connected, pause: async () => { connected = false; } });
  const result = await send([{ type: "key", key: "q" }, { type: "wait", ms: 100 }, { type: "key", key: "Enter" }], t);
  assert.equal((result as { code?: string }).code, "SESSION_DISCONNECTED");
  assert.equal((result as { sent?: number }).sent, 1);
  assert.deepEqual(writes, ["q"]);
});

test("cursor keys follow the program's mode when each key is sent", async () => {
  let app = false;
  const { t, writes } = target({
    applicationCursorKeys: () => app,
    pause: async () => { app = true; }, // e.g. htop started by the first keys
  });
  await send([{ type: "key", key: "Down" }, { type: "wait", ms: 500 }, { type: "key", key: "Down" }, { type: "key", key: "Ctrl+Down" }], t);
  assert.deepEqual(writes, ["\x1b[B", "\x1bOB", "\x1b[1;5B"], "modified keys never use the application form");
});

test("a terminal that stops accepting input ends the send", async () => {
  const { t } = target({ writeKey: () => false });
  const result = await send([{ type: "key", key: "q" }, { type: "key", key: "Enter" }], t);
  assert.deepEqual(result, { ok: false, code: "TERMINAL_UNAVAILABLE", sent: 0, error: "Terminal stopped accepting input after 0 key(s)." });
});

test("key delay paces between keys, not before the first", async () => {
  const { t, pauses } = target();
  await send([{ type: "key", key: "Down", repeat: 3 }], t, 20);
  assert.deepEqual(pauses, [20, 20]);
});

test("pressing only a modifier does not count as taking over", () => {
  for (const key of ["Shift", "Control", "Alt", "AltGraph", "Meta", "CapsLock"]) assert.equal(isUserTakeoverKey(key), false, key);
  for (const key of ["c", "Enter", "Escape", "ArrowDown", "F1", " "]) assert.equal(isUserTakeoverKey(key), true, key);
});

test("stopping the chat drops the keys still to be sent", async () => {
  let cancelled = false;
  const { t, writes } = target({ isCancelled: () => cancelled, pause: async () => { cancelled = true; } });
  const result = await send([{ type: "type", text: "apt upgrade" }, { type: "wait", ms: 2000 }, { type: "key", key: "Enter" }], t);
  assert.deepEqual(result, { ok: false, code: "CANCELLED", sent: 1, error: "Stopped after 1 key(s): the chat was stopped." });
  assert.deepEqual(writes, ["apt upgrade"]);
});

test("typing and pastes count as taking over; terminal replies and mouse reports do not", () => {
  for (const data of ["x", "\r", "\x1b[200~pasted\x1b[201~", "pasted text", "\x03"]) assert.equal(isUserTakeoverData(data), true, JSON.stringify(data));
  for (const data of ["\x1b[I", "\x1b[O", "\x1b[12;40R", "\x1b[?1;2c", "\x1b[<0;10;5M", "\x1b[<35;12;7m", "\x1b[M !!"]) {
    assert.equal(isUserTakeoverData(data), false, JSON.stringify(data));
  }
});
