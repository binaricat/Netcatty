"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");

const {
  SEND_KEYS_SERIAL_DEFAULT_KEY_DELAY_MS,
  createSendKeysHandler,
  normalizeActionsInput,
  normalizeWaitFor,
  trimScreenText,
  matchWaitFor,
} = require("./sendKeys.cjs");

const YES_ENTER = [{ type: "type", text: "y" }, { type: "key", key: "Enter" }];

/** Fake clock: sleep advances time instantly. */
function createDeps(overrides = {}) {
  const calls = { renderer: [], read: [], sleep: [] };
  let clock = 0;
  const deps = {
    isEnabled: () => true,
    resolveScopedSessionIds: () => ["s-1"],
    validateSessionScope: (sessionId) => (sessionId === "s-1" || sessionId === "serial-1" ? null : `Session "${sessionId}" is not in scope.`),
    getSessionProtocol: (sessionId) => (sessionId === "serial-1" ? "serial" : "ssh"),
    isSessionClosing: () => false,
    getActiveExecution: () => null,
    isTransferActive: async () => false,
    resolveOwner: () => ({ ok: true, webContents: { id: 7 } }),
    invokeRenderer: async (op, params, options) => {
      calls.renderer.push({ op, params, options });
      return { ok: true, sent: params.actions.length, echo: "\"y\" Enter" };
    },
    readContext: async (params, options) => {
      calls.read.push({ params, options });
      return { ok: true, content: "screen text", alternateScreen: false, readinessContext: "" };
    },
    sleep: async (ms) => { calls.sleep.push(ms); clock += ms; },
    now: () => clock,
    ...overrides,
  };
  return { deps, calls };
}

/** readContext that returns the given screens in order, then repeats the last. */
function screens(...list) {
  let index = 0;
  return async () => list[Math.min(index++, list.length - 1)];
}

test("normalizeActionsInput accepts arrays and JSON array strings, bounded", () => {
  assert.deepEqual(normalizeActionsInput(YES_ENTER), { ok: true, actions: YES_ENTER });
  assert.equal(normalizeActionsInput(JSON.stringify(YES_ENTER)).ok, true);
  assert.equal(normalizeActionsInput("nope").ok, false);
  assert.equal(normalizeActionsInput([]).ok, false);
  assert.equal(normalizeActionsInput(Array.from({ length: 33 }, () => ({}))).ok, false);
});

test("normalizeWaitFor takes a string, a list, or a JSON list of plain strings", () => {
  assert.deepEqual(normalizeWaitFor(undefined), { ok: true, patterns: [] });
  assert.deepEqual(normalizeWaitFor("[Y/n]"), { ok: true, patterns: ["[Y/n]"] });
  assert.deepEqual(normalizeWaitFor(["[Y/n]", "$ "]), { ok: true, patterns: ["[Y/n]", "$ "] });
  assert.deepEqual(normalizeWaitFor('["a","b"]'), { ok: true, patterns: ["a", "b"] });
  assert.deepEqual(normalizeWaitFor("[1]"), { ok: true, patterns: ["[1]"] }, "numbered prompt stays literal");
  assert.equal(normalizeWaitFor([""]).ok, false);
  assert.equal(normalizeWaitFor(["x".repeat(201)]).ok, false);
  assert.equal(normalizeWaitFor(Array.from({ length: 11 }, () => "x")).ok, false);
});

test("matchWaitFor: cursor line, new occurrences, or the changed screen in a TUI", () => {
  const yn = ["[Y/n]"];
  assert.equal(matchWaitFor({ ok: true, content: "x", readinessContext: "Continue? [Y/n] " }, yn, ""), "[Y/n]");
  // The answered prompt is still visible above the cursor: same count as before.
  const answered = "Continue? [Y/n] y\nGet:1 ...";
  assert.equal(matchWaitFor({ ok: true, content: answered, readinessContext: `${answered}\n` }, yn, "Continue? [Y/n] "), undefined);
  assert.equal(matchWaitFor({ ok: true, content: `${answered}\nReplace? [Y/n] `, readinessContext: "Replace? [Y/n] " }, yn, "Continue? [Y/n] "), "[Y/n]");
  // Output that already scrolled past the cursor (the command finished at once).
  assert.equal(matchWaitFor({ ok: true, content: "$ cmd\nGOT=[yes]\n$ ", readinessContext: "$ " }, ["GOT="], "$ "), "GOT=");
  assert.equal(matchWaitFor({ ok: true, content: "GOT=[old]\n$ ", readinessContext: "$ " }, ["GOT="], "GOT=[old]\n$ "), undefined);
  // The echo of the typed command is not new output.
  const typed = ["grep error app.log"];
  assert.equal(matchWaitFor({ ok: true, content: "$ grep error app.log\n", readinessContext: "" }, ["error"], "$ ", typed), undefined);
  assert.equal(matchWaitFor({ ok: true, content: "$ grep error app.log\nerror: x\n$ ", readinessContext: "$ " }, ["error"], "$ ", typed), "error");
  assert.equal(matchWaitFor({ ok: true, content: "same <Ok>", alternateScreen: true }, ["<Ok>"], "same <Ok>"), undefined);
  assert.equal(matchWaitFor({ ok: true, content: "new <Ok>", alternateScreen: true }, ["<Ok>"], "same <Ok>"), "<Ok>");
  assert.equal(matchWaitFor({ ok: true, content: "a [Y/n]\nlast [Y/n]\n\n" }, yn, "a [Y/n]\nlast [Y/n]\n\n"), "[Y/n]", "snapshot: last non-empty line");
  assert.equal(matchWaitFor({ ok: false }, yn, ""), undefined);
});

test("refuses when the Safety setting is off, before touching the terminal", async () => {
  const { deps, calls } = createDeps({ isEnabled: () => false });
  const result = await createSendKeysHandler(deps)({ sessionId: "s-1", actions: YES_ENTER });
  assert.equal(result.code, "SEND_KEYS_DISABLED");
  assert.equal(calls.renderer.length, 0);
});

test("sends actions to the owning renderer and returns echo and screen", async () => {
  const { deps, calls } = createDeps();
  const result = await createSendKeysHandler(deps)({ chatSessionId: "c-1", actions: YES_ENTER });
  assert.deepEqual(result, {
    ok: true,
    sessionId: "s-1",
    sent: 2,
    echo: "\"y\" Enter",
    screen: { ok: true, content: "screen text", alternateScreen: false },
  });
  assert.equal(calls.renderer[0].op, "terminal.sendKeys");
  assert.deepEqual(calls.renderer[0].params, { sessionId: "s-1", actions: YES_ENTER, keyDelayMs: 0 });
  assert.deepEqual(calls.renderer[0].options.webContents, { id: 7 });
  assert.deepEqual(calls.sleep, [400]);
  assert.equal(calls.read.length, 1, "no pre-send read without waitFor/quietMs");
});

test("waitFor ignores the answered prompt and returns when the next prompt is at the cursor", async () => {
  const { deps } = createDeps({
    readContext: screens(
      { ok: true, content: "Continue? [Y/n] ", readinessContext: "Continue? [Y/n] " }, // before sending
      { ok: true, content: "Continue? [Y/n] y\nGet:1 ...", readinessContext: "Continue? [Y/n] y\nGet:1 ...\n" },
      { ok: true, content: "Continue? [Y/n] y\nGet:1 ...\nReplace config? [Y/n] ", readinessContext: "Continue? [Y/n] y\nGet:1 ...\nReplace config? [Y/n] " },
    ),
  });
  const result = await createSendKeysHandler(deps)({ sessionId: "s-1", actions: YES_ENTER, waitFor: ["[Y/n]"] });
  assert.equal(result.wait, "matched");
  assert.equal(result.matched, "[Y/n]");
  assert.match(result.screen.content, /Replace config\? \[Y\/n\]$/);
});

test("in a full-screen program waitFor matches only after the screen changed", async () => {
  const menu = { ok: true, content: "Pick one: <Ok>", alternateScreen: true };
  const { deps } = createDeps({
    readContext: screens(menu, menu, { ok: true, content: "Done <Ok>", alternateScreen: true }),
  });
  const result = await createSendKeysHandler(deps)({ sessionId: "s-1", actions: YES_ENTER, waitFor: "<Ok>" });
  assert.equal(result.wait, "matched");
  assert.equal(result.screen.content, "Done <Ok>");
});

test("quietMs returns once the screen stops changing", async () => {
  const { deps, calls } = createDeps({
    readContext: screens(
      { ok: true, content: "before" },
      { ok: true, content: "10%" },
      { ok: true, content: "50%" },
      { ok: true, content: "done" },
    ),
  });
  const result = await createSendKeysHandler(deps)({ sessionId: "s-1", actions: YES_ENTER, quietMs: 1000 });
  assert.equal(result.wait, "quiet");
  assert.equal(result.screen.content, "done");
  // 3 changing polls, then 4 more unchanged polls (1000 ms) at 250 ms each.
  assert.equal(calls.sleep.filter((ms) => ms === 250).length, 7);
});

test("times out without failing: keys were sent and the screen is returned", async () => {
  const { deps } = createDeps({ readContext: async () => ({ ok: true, content: "still busy", readinessContext: "" }) });
  const result = await createSendKeysHandler(deps)({ sessionId: "s-1", actions: YES_ENTER, waitFor: "$ ", timeoutMs: 1000 });
  assert.equal(result.ok, true);
  assert.equal(result.wait, "timeout");
  assert.equal(result.screen.content, "still busy");
});

test("stops waiting when the chat is cancelled", async () => {
  let cancelled = false;
  const { deps } = createDeps({
    readContext: async () => { cancelled = true; return { ok: true, content: "x", readinessContext: "" }; },
    isCancelled: () => cancelled,
  });
  const result = await createSendKeysHandler(deps)({ chatSessionId: "c-1", sessionId: "s-1", actions: YES_ENTER, waitFor: "$ " });
  assert.equal(result.wait, "cancelled");
});

test("timeoutMs and keyDelayMs are clamped; serial sessions default to a small key delay", async () => {
  const { deps, calls } = createDeps({ resolveScopedSessionIds: () => ["serial-1"] });
  const handler = createSendKeysHandler(deps);
  await handler({ actions: YES_ENTER });
  assert.equal(calls.renderer[0].params.keyDelayMs, SEND_KEYS_SERIAL_DEFAULT_KEY_DELAY_MS);
  await handler({ sessionId: "s-1", actions: YES_ENTER, keyDelayMs: 10_000 });
  assert.equal(calls.renderer[1].params.keyDelayMs, 500);

  const slow = createDeps({ readContext: async () => ({ ok: true, content: "x", readinessContext: "" }) });
  const result = await createSendKeysHandler(slow.deps)({ sessionId: "s-1", actions: YES_ENTER, waitFor: "$ ", timeoutMs: 999_999 });
  assert.equal(result.wait, "timeout");
  assert.equal(slow.calls.sleep.reduce((sum, ms) => sum + ms, 0), 30_000);
});

test("a second call on the same session is refused while the first runs", async () => {
  let release;
  const gate = new Promise((resolve) => { release = resolve; });
  const { deps } = createDeps({
    invokeRenderer: async () => { await gate; return { ok: true, sent: 1, echo: "q" }; },
  });
  const handler = createSendKeysHandler(deps);
  const first = handler({ sessionId: "s-1", actions: [{ type: "key", key: "q" }] });
  const second = await handler({ sessionId: "s-1", actions: [{ type: "key", key: "q" }] });
  assert.equal(second.code, "SEND_IN_PROGRESS");
  release();
  assert.equal((await first).ok, true);
  assert.equal((await handler({ sessionId: "s-1", actions: [{ type: "key", key: "q" }] })).ok, true, "lock is released");
});

test("requires sessionId when the scope has several terminals, and enforces scope", async () => {
  const { deps } = createDeps({ resolveScopedSessionIds: () => ["s-1", "s-2"] });
  const handler = createSendKeysHandler(deps);
  assert.match((await handler({ actions: YES_ENTER })).error, /sessionId is required/);
  assert.match((await handler({ sessionId: "other", actions: YES_ENTER })).error, /not in scope/);
});

test("rejects remote desktop sessions and bad input before sending", async () => {
  const rd = createDeps({ getSessionProtocol: () => "rdp" });
  assert.match((await createSendKeysHandler(rd.deps)({ sessionId: "s-1", actions: YES_ENTER })).error, /remote_desktop_act/);
  const { deps, calls } = createDeps();
  const handler = createSendKeysHandler(deps);
  assert.equal((await handler({ sessionId: "s-1", actions: [] })).code, "INVALID_ACTIONS");
  assert.equal((await handler({ sessionId: "s-1", actions: YES_ENTER, waitFor: [""] })).code, "INVALID_WAIT_FOR");
  assert.equal(calls.renderer.length + rd.calls.renderer.length, 0);
});

test("refuses while a blocking terminal_execute runs, but allows terminal_start jobs", async () => {
  let active = { kind: "exec" };
  const { deps, calls } = createDeps({ getActiveExecution: () => active });
  const handler = createSendKeysHandler(deps);
  assert.equal((await handler({ sessionId: "s-1", actions: YES_ENTER })).code, "SESSION_BUSY");
  assert.equal(calls.renderer.length, 0);
  active = { kind: "job" };
  assert.equal((await handler({ sessionId: "s-1", actions: YES_ENTER })).ok, true);
});

test("refuses during a file transfer and releases the session lock", async () => {
  let transfer = true;
  const { deps, calls } = createDeps({ isTransferActive: async () => transfer });
  const handler = createSendKeysHandler(deps);
  assert.equal((await handler({ sessionId: "s-1", actions: YES_ENTER })).code, "TRANSFER_ACTIVE");
  assert.equal(calls.renderer.length, 0);
  transfer = false;
  assert.equal((await handler({ sessionId: "s-1", actions: YES_ENTER })).ok, true);
});

test("surfaces renderer failures, including user preemption with the sent count", async () => {
  const { deps } = createDeps({
    invokeRenderer: async () => ({ ok: false, code: "USER_PREEMPTED", sent: 1, error: "Stopped after 1 key(s)." }),
  });
  const result = await createSendKeysHandler(deps)({ sessionId: "s-1", actions: YES_ENTER });
  assert.deepEqual(result, { ok: false, code: "USER_PREEMPTED", sent: 1, error: "Stopped after 1 key(s)." });
});

test("returned screen drops trailing blank rows and trailing spaces", async () => {
  assert.equal(trimScreenText("$ top   \nline 2\t\n\n   \n\n"), "$ top\nline 2");
  assert.equal(trimScreenText(undefined), "");
  const { deps } = createDeps({ readContext: async () => ({ ok: true, content: "[Y/n] y  \n\n\n" }) });
  const result = await createSendKeysHandler(deps)({ sessionId: "s-1", actions: YES_ENTER });
  assert.equal(result.screen.content, "[Y/n] y");
});

test("a failed screen read does not hide that the keys were sent", async () => {
  const { deps } = createDeps({ readContext: async () => ({ ok: false, error: "draining" }) });
  const result = await createSendKeysHandler(deps)({ sessionId: "s-1", actions: YES_ENTER });
  assert.equal(result.ok, true);
  assert.deepEqual(result.screen, { ok: false, error: "draining" });
});

test("quietMs 0 means off, not the 200 ms minimum", async () => {
  const { deps, calls } = createDeps();
  const result = await createSendKeysHandler(deps)({ sessionId: "s-1", actions: YES_ENTER, quietMs: 0 });
  assert.equal(result.wait, undefined);
  assert.deepEqual(calls.sleep, [400]);
});
