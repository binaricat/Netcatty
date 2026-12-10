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
    validateSessionScope: (sessionId) => (sessionId === "s-1" || sessionId === "serial-1" ? null : `Session "${sessionId}" is not in scope.`),
    getSessionProtocol: (sessionId) => (sessionId === "serial-1" ? "serial" : "ssh"),
    isSessionClosing: () => false,
    getActiveExecution: () => null,
    isCommandPending: () => false,
    activeSends: new Set(),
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

test("matchWaitFor: cursor line once the cursor moved on, new occurrences, or the changed screen in a TUI", () => {
  const yn = ["[Y/n]"];
  const at = (text) => ({ ok: true, content: text, readinessContext: text });
  const prompt = at("Get:1 ...\nContinue? [Y/n] ");
  // Before the answer's echo arrives (slow link) and after it, the cursor is
  // still on the answered prompt: no match.
  assert.equal(matchWaitFor(prompt, yn, prompt, ["y"]), undefined);
  assert.equal(matchWaitFor(at("Get:1 ...\nContinue? [Y/n] y"), yn, prompt, ["y"]), undefined);
  assert.equal(matchWaitFor(at("Get:1 ...\nContinue? [Y/n] y\nUnpacking ...\n"), yn, prompt, ["y"]), undefined);
  // The next prompt is a new cursor line.
  assert.equal(matchWaitFor(at("Continue? [Y/n] y\nUnpacking ...\nReplace? [Y/n] "), yn, prompt, ["y"]), "[Y/n]");
  // A prompt printed over the cursor line in place (\r) also counts.
  assert.equal(matchWaitFor(at("Retry? [Y/n] "), yn, at("Downloading 50%")), "[Y/n]");
  // A shell prompt that has not run the command yet is not a match; the next one is.
  const shell = at("user@h:~$ ");
  assert.equal(matchWaitFor(shell, ["$ "], shell, ["ls"]), undefined);
  assert.equal(matchWaitFor(at("user@h:~$ ls"), ["$ "], shell, ["ls"]), undefined);
  assert.equal(matchWaitFor(at("user@h:~$ ls\nfile\nuser@h:~$ "), ["$ "], shell, ["ls"]), "$ ");
  // Output that already scrolled past the cursor (the command finished at once).
  assert.equal(matchWaitFor({ ok: true, content: "$ cmd\nGOT=[yes]\n$ ", readinessContext: "$ " }, ["GOT="], at("$ ")), "GOT=");
  assert.equal(matchWaitFor({ ok: true, content: "GOT=[old]\n$ ", readinessContext: "$ " }, ["GOT="], at("GOT=[old]\n$ ")), undefined);
  // The echo of the typed command is not new output.
  const typed = ["grep error app.log"];
  assert.equal(matchWaitFor({ ok: true, content: "$ grep error app.log\n", readinessContext: "" }, ["error"], at("$ "), typed), undefined);
  assert.equal(matchWaitFor({ ok: true, content: "$ grep error app.log\nerror: x\n$ ", readinessContext: "$ " }, ["error"], at("$ "), typed), "error");
  // Full-screen programs: the whole screen, once it changed.
  const menu = { ok: true, content: "same <Ok>", alternateScreen: true };
  assert.equal(matchWaitFor(menu, ["<Ok>"], menu), undefined);
  assert.equal(matchWaitFor({ ok: true, content: "new <Ok>", alternateScreen: true }, ["<Ok>"], menu), "<Ok>");
  // Snapshot readers (no cursor): the last non-empty line stands in for it.
  assert.equal(matchWaitFor({ ok: true, content: "a\nlast [Y/n]\n\n" }, yn, { ok: true, content: "a\n" }), "[Y/n]");
  assert.equal(matchWaitFor({ ok: true, content: "a\nlast [Y/n]\n\n" }, yn, { ok: true, content: "a\nlast [Y/n]\n" }), undefined);
  // Without a usable screen read before the keys, the cursor line still counts.
  assert.equal(matchWaitFor(prompt, yn, null), "[Y/n]");
  assert.equal(matchWaitFor({ ok: false }, yn, null), undefined);
});

test("refuses when the Safety setting is off, before touching the terminal", async () => {
  const { deps, calls } = createDeps({ isEnabled: () => false });
  const result = await createSendKeysHandler(deps)({ sessionId: "s-1", actions: YES_ENTER });
  assert.equal(result.code, "SEND_KEYS_DISABLED");
  assert.equal(calls.renderer.length, 0);
});

test("sends actions to the owning renderer and returns echo and screen", async () => {
  const { deps, calls } = createDeps();
  const result = await createSendKeysHandler(deps)({ chatSessionId: "c-1", sessionId: "s-1", actions: YES_ENTER });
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

test("stops waiting when the chat is cancelled after the keys were sent", async () => {
  let cancelled = false;
  let reads = 0;
  const { deps } = createDeps({
    // The first read is the screen before the keys; cancel while waiting after them.
    readContext: async () => { reads += 1; if (reads > 1) cancelled = true; return { ok: true, content: "x", readinessContext: "" }; },
    isCancelled: () => cancelled,
  });
  const result = await createSendKeysHandler(deps)({ chatSessionId: "c-1", sessionId: "s-1", actions: YES_ENTER, waitFor: "$ " });
  assert.equal(result.wait, "cancelled");
});

test("a stopped chat sends nothing", async () => {
  const { deps, calls } = createDeps({ isCancelled: () => true });
  const result = await createSendKeysHandler(deps)({ chatSessionId: "c-1", sessionId: "s-1", actions: YES_ENTER });
  assert.equal(result.code, "CANCELLED");
  assert.equal(calls.renderer.length, 0);
});

test("cancelForChat reaches the renderer of that chat's send in progress, and only that chat's", async () => {
  let finish;
  const { deps, calls } = createDeps({
    invokeRenderer: async (op, params, options) => {
      calls.renderer.push({ op, params, options });
      if (op === "terminal.sendKeys") await new Promise((resolve) => { finish = resolve; });
      return { ok: true, sent: 2, echo: "\"y\" Enter" };
    },
  });
  const handler = createSendKeysHandler(deps);
  const sending = handler({ chatSessionId: "c-1", sessionId: "s-1", actions: YES_ENTER });
  while (!finish) await new Promise((resolve) => setImmediate(resolve));
  handler.cancelForChat("other-chat");
  handler.cancelForChat(undefined);
  assert.equal(calls.renderer.filter((call) => call.op === "terminal.sendKeys.cancel").length, 0);
  handler.cancelForChat("c-1");
  const cancel = calls.renderer.find((call) => call.op === "terminal.sendKeys.cancel");
  assert.deepEqual(cancel.params, { sessionId: "s-1" });
  assert.deepEqual(cancel.options.webContents, { id: 7 }, "sent to the window that owns the terminal");
  finish();
  await sending;
  handler.cancelForChat("c-1");
  assert.equal(calls.renderer.filter((call) => call.op === "terminal.sendKeys.cancel").length, 1, "nothing in flight after the send");
});

test("timeoutMs and keyDelayMs are clamped; serial sessions default to a small key delay", async () => {
  const { deps, calls } = createDeps();
  const handler = createSendKeysHandler(deps);
  await handler({ sessionId: "serial-1", actions: YES_ENTER });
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

test("requires sessionId (never inferred, so approval names the terminal), and enforces scope", async () => {
  const { deps, calls } = createDeps();
  const handler = createSendKeysHandler(deps);
  assert.match((await handler({ actions: YES_ENTER })).error, /sessionId is required/);
  assert.match((await handler({ sessionId: "  ", actions: YES_ENTER })).error, /sessionId is required/);
  assert.equal(calls.renderer.length, 0);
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

test("refuses a session that is closing", async () => {
  const { deps, calls } = createDeps({ isSessionClosing: () => true });
  const result = await createSendKeysHandler(deps)({ sessionId: "s-1", actions: YES_ENTER });
  assert.equal(result.ok, false);
  assert.match(result.error, /is closing/);
  assert.equal(calls.renderer.length, 0);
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

test("refuses while a command awaits approval or starts on the session", async () => {
  let pending = true;
  const { deps, calls } = createDeps({ isCommandPending: () => pending });
  const handler = createSendKeysHandler(deps);
  const result = await handler({ sessionId: "s-1", actions: YES_ENTER });
  assert.equal(result.code, "SESSION_BUSY");
  assert.match(result.error, /awaiting approval or starting/);
  assert.equal(calls.renderer.length, 0);
  pending = false;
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
