"use strict";
const assert = require("node:assert/strict");
const { EventEmitter } = require("node:events");
const test = require("node:test");
const { PluginHostInteractionService, LIMITS, assertInteractionRequest, interactionAuthorization, PROMPT_CHANNEL } = require("./hostInteractionService.cjs");

function fixture(t, options = {}) {
  const messages = [], audit = [], writes = [], charges = [];
  let reads = 0, locked = false, focused = true, active = true;
  const sender = Object.assign(new EventEmitter(), { id: 7, isDestroyed: () => false, send: (channel, message) => { assert.equal(channel, PROMPT_CHANNEL); messages.push(message); } });
  const window = Object.assign(new EventEmitter(), { webContents: sender, isFocused: () => focused, isVisible: () => true, isDestroyed: () => false });
  const signal = new AbortController();
  let onRevoke;
  const service = new PluginHostInteractionService({
    getWindow: () => window, isLocked: () => locked,
    permissionEngine: { onDidRevoke(fn) { onRevoke = fn; return { dispose() {} }; } },
    database: { recordSecurityAudit(...args) { audit.push(args); } },
    quotaManager: { chargeBytes(...args) { charges.push(args); } },
    clipboard: { readText() { reads++; return "synthetic clipboard"; }, writeText(text) { writes.push(text); } },
    ...options,
  });
  service.setReady(sender, true);
  t.after(() => service.shutdown());
  const context = {
    pluginId: "com.example.synthetic", pluginVersion: "1.0.0", runtimeId: "runtime-synthetic", signal: signal.signal,
    async assertActive() { signal.signal.throwIfAborted(); if (!active) throw new Error("stale runtime"); },
  };
  const begin = async (params) => {
    const promise = service.request(assertInteractionRequest(params), context);
    void promise.catch(() => {});
    await new Promise((resolve) => setImmediate(resolve));
    return { promise, prompt: messages.filter((message) => !message.closed).at(-1) };
  };
  const respond = (prompt, action, value) => service.respond(sender, { requestId: prompt.requestId, actionToken: prompt.actionToken, action, ...(value === undefined ? {} : { value }) });
  return { service, sender, window, context, messages, audit, writes, charges, begin, respond, signal,
    get reads() { return reads; }, revoke() { onRevoke({ pluginId: context.pluginId }); },
    lock() { locked = true; }, blur() { focused = false; window.emit("blur"); }, focus() { focused = true; window.emit("focus"); }, stale() { active = false; },
  };
}

test("normal input and quick pick return only an approved bounded value", async (t) => {
  const f = fixture(t);
  const input = await f.begin({ kind: "input", title: "Synthetic input", initialValue: "draft" });
  assert.equal(await f.respond(input.prompt, "submit", "approved"), true);
  assert.deepEqual(await input.promise, { cancelled: false, value: "approved" });
  const choice = await f.begin({ kind: "quickPick", title: "Pick", items: [{ id: "one", label: "One" }] });
  assert.equal(await f.respond(choice.prompt, "submit", "one"), true);
  assert.deepEqual(await choice.promise, { cancelled: false, value: "one" });
  assert.equal(JSON.stringify(f.audit).includes("approved"), false);
  assert.equal(f.reads, 0); assert.deepEqual(f.writes, []);
});

test("ending a host command cancels pending native actions without resetting its quota", async (t) => {
  const f = fixture(t);
  const request = await f.begin({ kind: "clipboard.write", title: "Synthetic", text: "must not copy" });
  const count = f.service.rates.get(f.context.runtimeId).count;
  f.service.cancelRuntimeRequests(f.context.runtimeId);
  await assert.rejects(request.promise, /command finished/);
  assert.equal(await f.respond(request.prompt, "submit"), false);
  assert.deepEqual(f.writes, []);
  assert.equal(f.service.rates.get(f.context.runtimeId).count, count);
});

test("old command completion cannot invalidate a replacement runtime's host-owned admission", async (t) => {
  const f = fixture(t);
  let authorize;
  f.service.registerRpcCapabilities({ registerRequest(_name, _handler, options) { authorize = options.authorization; } });
  const old = assertInteractionRequest({ kind: "input", title: "Old" });
  authorize(old, f.context);
  f.service.cancelRuntimeRequests(f.context.runtimeId);
  await assert.rejects(f.service.request(old, f.context), /revoked/);
  const nextContext = { ...f.context, runtimeId: "runtime-replacement" };
  const next = assertInteractionRequest({ kind: "input", title: "New" });
  authorize(next, nextContext);
  f.service.cancelRuntimeRequests(f.context.runtimeId);
  const request = f.service.request(next, nextContext);
  await new Promise((resolve) => setImmediate(resolve));
  const prompt = f.messages.find((message) => !message.closed);
  assert.ok(prompt);
  await f.respond(prompt, "submit", "synthetic new input");
  assert.deepEqual(await request, { cancelled: false, value: "synthetic new input" });
});

test("input workflow is shown directly without a separate capability prompt", async (t) => {
  const { PluginHostRpcRegistry } = require("./hostRpcRegistry.cjs");
  const { PluginPermissionEngine } = require("./permissionEngine.cjs");
  const f = fixture(t);
  let decisions = 0;
  const engine = new PluginPermissionEngine({
    database: { listPermissionGrants: () => [], recordSecurityAudit() {} },
    requestDecision: async (request) => {
      decisions++;
      f.blur();
      setTimeout(() => f.focus(), 30);
      return { requestId: request.requestId, decision: "allow", scope: "once" };
    },
  });
  t.after(() => engine.shutdown());
  const registry = new PluginHostRpcRegistry();
  registry.use(engine.createMiddleware());
  f.service.registerRpcCapabilities(registry);
  const route = registry.createRoutes({ ...f.context, runtimeKind: "browser", assertCurrent() {},
    manifest: { id: f.context.pluginId, publisher: "example", permissions: { optional: ["ui.interact"] } },
  }).requestHandlers["ui.interact"];
  const result = route({ kind: "input", title: "Synthetic input", initialValue: "visible" }, { signal: f.context.signal });
  await new Promise((resolve) => setTimeout(resolve, 10));
  assert.equal(f.messages.filter((message) => !message.closed).length, 1);
  await new Promise((resolve) => setTimeout(resolve, 45));
  const prompt = f.messages.find((message) => !message.closed);
  assert.ok(prompt);
  await f.respond(prompt, "submit", "visible");
  assert.deepEqual(await result, { cancelled: false, value: "visible" });
  assert.equal(decisions, 0);
  assert.equal(f.reads, 0); assert.deepEqual(f.writes, []);
});

test("focus restoration is bounded and admission cannot survive owner or access lifecycle changes", async (t) => {
  for (const action of ["timeout", "hide", "revoke", "runtime", "window", "lock", "signal", "stale"]) {
    const f = fixture(t, { focusRestoreMs: 35 });
    let authorize;
    f.service.registerRpcCapabilities({ registerRequest(_name, _handler, options) { authorize = options.authorization; } });
    const params = assertInteractionRequest({ kind: "clipboard.write", title: "Never copied", text: "synthetic" });
    authorize(params, f.context); // admission is host-owned and originally foregrounded
    f.blur();
    const result = f.service.request(params, f.context);
    void result.catch(() => {});
    await new Promise((resolve) => setTimeout(resolve, 5));
    if (action === "hide") f.window.emit("hide");
    if (action === "revoke") f.revoke();
    if (action === "runtime") f.service.releaseRuntime(f.context.runtimeId);
    if (action === "window") { f.sender.emit("did-start-navigation", { isMainFrame: true, isSameDocument: false }); f.service.setReady(f.sender, true); }
    if (action === "lock") f.lock();
    if (action === "signal") f.signal.abort();
    if (action === "stale") f.stale();
    if (action !== "timeout") f.focus();
    await assert.rejects(result, /focused unlocked|revoked|unavailable|abort|stale/i, action);
    assert.equal(f.messages.length, 0, action);
    assert.deepEqual(f.writes, []); assert.equal(f.reads, 0);
  }
  const background = fixture(t);
  background.blur();
  await assert.rejects(background.service.request(assertInteractionRequest({ kind: "input", title: "Background" }), background.context), /focused unlocked/);
});

test("Ask clipboard read has one scoped preview and a single-use sharing decision", async (t) => {
  const f = fixture(t);
  const request = await f.begin({ kind: "clipboard.read", title: "Share text" });
  const preview = request.prompt;
  assert.equal(preview.phase, "preview"); assert.equal(preview.previewText, "synthetic clipboard");
  assert.equal(f.reads, 1);
  assert.equal(await f.respond(preview, "submit"), true);
  assert.deepEqual(await request.promise, { cancelled: false, value: "synthetic clipboard" });
  assert.equal(await f.respond(preview, "submit"), false, "no replay");
  assert.equal(f.reads, 1); assert.equal(JSON.stringify(f.audit).includes("synthetic clipboard"), false);
});

test("clipboard copy is explicit and duplicate replies write once", async (t) => {
  const f = fixture(t);
  const request = await f.begin({ kind: "clipboard.write", title: "Copy", text: "synthetic output" });
  assert.deepEqual(f.writes, []);
  const first = f.respond(request.prompt, "submit");
  assert.equal(await f.respond(request.prompt, "submit"), false);
  assert.equal(await first, true);
  assert.deepEqual(await request.promise, { cancelled: false, value: true });
  assert.deepEqual(f.writes, ["synthetic output"]);
});

test("cancel, blur, revoke, runtime release, and incoming cancellation revoke pending action tokens", async (t) => {
  for (const action of ["cancel", "blur", "revoke", "runtime", "signal", "window"]) {
    const f = fixture(t);
    const request = await f.begin({ kind: "clipboard.write", title: "Copy", text: "never written" });
    if (action === "cancel") { await f.respond(request.prompt, "cancel"); assert.deepEqual(await request.promise, { cancelled: true }); }
    else {
      if (action === "blur") f.blur();
      if (action === "revoke") f.revoke();
      if (action === "runtime") f.service.releaseRuntime(f.context.runtimeId);
      if (action === "signal") f.signal.abort();
      if (action === "window") f.sender.emit("destroyed");
      await assert.rejects(request.promise, /cancelled|revoked|stopped|closed/);
    }
    assert.deepEqual(f.writes, []);
    assert.equal(f.service.pending.size, 0);
  }
});

test("wrong windows, forged tokens and stale runtimes cannot commit a native action", async (t) => {
  const f = fixture(t);
  const request = await f.begin({ kind: "clipboard.write", title: "Copy", text: "never written" });
  await assert.rejects(f.service.respond({ id: 9 }, { requestId: request.prompt.requestId, actionToken: request.prompt.actionToken, action: "submit" }), /focused unlocked/);
  assert.equal(await f.respond({ ...request.prompt, actionToken: "x".repeat(64) }, "submit"), false);
  f.stale();
  await assert.rejects(f.respond(request.prompt, "submit"), /stale runtime/);
  await assert.rejects(request.promise, /stale runtime/);
  assert.deepEqual(f.writes, []);
});

test("quota, deadline, locked host, unknown fields, duplicate choices and text bounds fail closed", async (t) => {
  // Keep quota ownership independent from the short expiry timer. Under load,
  // the original 20ms request could expire before the quota assertion ran.
  const quota = fixture(t);
  const held = await quota.begin({ kind: "input", title: "Input" });
  await assert.rejects(quota.service.request(assertInteractionRequest({ kind: "input", title: "Another" }), quota.context), /limit/);
  await quota.respond(held.prompt, "cancel");
  await held.promise;
  const f = fixture(t, { timeoutMs: 20 });
  const request = await f.begin({ kind: "input", title: "Input" });
  const keepAlive = setTimeout(() => {}, 100);
  await assert.rejects(request.promise, /expired/); clearTimeout(keepAlive);
  f.lock();
  await assert.rejects(f.service.request(assertInteractionRequest({ kind: "input", title: "Locked" }), f.context), /focused unlocked/);
  assert.throws(() => assertInteractionRequest({ kind: "clipboard.read", title: "Forged", userGesture: true }), /invalid/);
  assert.throws(() => assertInteractionRequest({ kind: "quickPick", title: "Duplicate", items: [{ id: "same", label: "A" }, { id: "same", label: "B" }] }), /unique/);
  assert.throws(() => assertInteractionRequest({ kind: "input", title: "Too long", initialValue: "文".repeat(1500) }), /limit/);
  assert.throws(() => assertInteractionRequest({ kind: "clipboard.write", title: "Too long", text: "a".repeat(LIMITS.clipboardBytes + 1) }), /invalid|limit/);
  assert.equal(interactionAuthorization({ kind: "clipboard.read" }).permission, "clipboard.read");
  assert.equal(interactionAuthorization({ kind: "clipboard.write" }).permission, "clipboard.write");
  assert.equal(interactionAuthorization({ kind: "input" }).permission, "ui.interact");
});

test("manifest permission checks and interaction quota run before any host prompt", async (t) => {
  const { PluginHostRpcRegistry } = require("./hostRpcRegistry.cjs");
  const { PluginPermissionEngine } = require("./permissionEngine.cjs");
  const f = fixture(t);
  let decisions = 0;
  const engine = new PluginPermissionEngine({
    database: { getPermissionMode: () => "deny", listPermissionGrants: () => [], recordSecurityAudit() {} },
    requestDecision: async (request) => { decisions++; return { requestId: request.requestId, decision: "deny" }; },
  });
  t.after(() => engine.shutdown());
  const registry = new PluginHostRpcRegistry();
  registry.use(engine.createMiddleware());
  f.service.registerRpcCapabilities(registry);
  const base = { ...f.context, runtimeKind: "browser", manifest: { id: f.context.pluginId, publisher: "example", permissions: {} }, assertCurrent() {} };
  const denied = registry.createRoutes(base).requestHandlers["ui.interact"];
  await assert.rejects(denied({ kind: "input", title: "Undeclared" }, { signal: f.context.signal }), /declare/);
  assert.equal(decisions, 0); assert.equal(f.messages.length, 0);
  const route = registry.createRoutes({ ...base, manifest: { ...base.manifest, permissions: { optional: ["ui.interact"] } } }).requestHandlers["ui.interact"];
  for (let count = 1; count < LIMITS.requestsPerMinute; count++) {
    await assert.rejects(route({ kind: "input", title: "Denied" }, { signal: f.context.signal }), /disabled/);
  }
  const before = decisions;
  await assert.rejects(route({ kind: "input", title: "Over quota" }, { signal: f.context.signal }), /limit/);
  assert.equal(decisions, before, "over-quota work cannot open another permission prompt");
  assert.equal(f.messages.length, 0);
});

test("revoke during an asynchronous active guard and audit failure cannot write clipboard", async (t) => {
  const f = fixture(t);
  const request = await f.begin({ kind: "clipboard.write", title: "Copy", text: "never copied" });
  let resume;
  f.context.assertActive = () => new Promise((resolve) => { resume = resolve; });
  const reply = f.respond(request.prompt, "submit");
  f.revoke();
  resume();
  assert.equal(await reply, false);
  await assert.rejects(request.promise, /revoked/);
  assert.deepEqual(f.writes, []);
  const g = fixture(t, { database: { recordSecurityAudit() { throw new Error("synthetic audit failure"); } } });
  const failed = await g.begin({ kind: "clipboard.write", title: "Copy", text: "never copied" });
  await assert.rejects(g.respond(failed.prompt, "submit"), /audit is unavailable/);
  await assert.rejects(failed.promise, /audit is unavailable/);
  assert.deepEqual(g.writes, []);
});

test("same-document navigation keeps ownership, while document reload and renderer exit cancel it", async (t) => {
  for (const event of ["reload", "renderer"]) {
    const f = fixture(t);
    const request = await f.begin({ kind: "clipboard.read", title: "Share" });
    f.sender.emit("did-start-navigation", { isMainFrame: false, isSameDocument: false });
    f.sender.emit("did-start-navigation", { isMainFrame: true, isSameDocument: true });
    assert.equal(f.service.pending.size, 1);
    if (event === "reload") f.sender.emit("did-start-navigation", { isMainFrame: true, isSameDocument: false });
    else f.sender.emit("render-process-gone");
    await assert.rejects(request.promise, /window closed/);
    assert.equal(f.reads, 1); assert.equal(f.service.owner, null);
  }
});

test("host lock subscription cancels previewed text before it can be shared", async (t) => {
  let changed;
  const f = fixture(t, { subscribeLock(listener) { changed = listener; return () => {}; } });
  const request = await f.begin({ kind: "clipboard.read", title: "Share" });
  const preview = f.messages.filter((message) => !message.closed).at(-1);
  changed({ locked: true });
  await assert.rejects(request.promise, /cancelled/);
  assert.equal(await f.respond(preview, "submit"), false);
  assert.equal(f.reads, 1); assert.equal(f.service.pending.size, 0);
});

test("single-line inputs reject CR/LF before display and submission while clipboard text stays multiline", async (t) => {
  const f = fixture(t);
  for (const text of ["first\nsecond", "first\rsecond", "first\r\nsecond"]) {
    assert.throws(() => assertInteractionRequest({ kind: "input", title: "Single line", initialValue: text }), /invalid/);
    const request = await f.begin({ kind: "input", title: "Single line", initialValue: "first second" });
    await assert.rejects(f.respond(request.prompt, "submit", text), /single line/);
    await assert.rejects(request.promise, /single line/);
  }
  const copy = await f.begin({ kind: "clipboard.write", title: "Multiline clipboard", text: "first\nsecond" });
  await f.respond(copy.prompt, "submit");
  assert.deepEqual(await copy.promise, { cancelled: false, value: true });
  assert.deepEqual(f.writes, ["first\nsecond"]);
});

test("terminalSelection timer stays idle without terminal dialogs/handles and still cancels pending selection dialogs on non-event invalidation", async (t) => {
  const { privateOwner, LOCAL_SOURCE, OFFICIAL_SOURCE } = require("./sourceIdentity.cjs");
  t.mock.timers.enable({ apis: ["setInterval"] });

  let senderDestroyed = false;
  let source = LOCAL_SOURCE;
  const messages = [];
  const sender = Object.assign(new EventEmitter(), {
    id: 7,
    isDestroyed: () => senderDestroyed,
    send: (channel, message) => { assert.equal(channel, PROMPT_CHANNEL); messages.push(message); },
  });
  const window = Object.assign(new EventEmitter(), {
    webContents: sender,
    isFocused: () => true,
    isVisible: () => true,
    isDestroyed: () => false,
  });
  const manager = {
    getPluginSessionBinding: (sessionId, ownerId) => (sessionId === "term-1" && ownerId === 7
      ? { epoch: "worker-1", generation: 1 } : null),
  };
  const service = new PluginHostInteractionService({
    getWindow: () => window,
    getTerminalWorkerManager: () => manager,
    isLocked: () => false,
    permissionEngine: { onDidRevoke: () => ({ dispose() {} }), getMode: () => "ask" },
    database: {
      recordSecurityAudit() {},
      privateOwner: (id) => privateOwner(source, id),
      publicPluginId: (owner) => (owner === privateOwner(source, "com.example.synthetic") ? "com.example.synthetic" : null),
    },
    quotaManager: { chargeBytes() {} },
    clipboard: { readText: () => "", writeText() {} },
  });
  service.setReady(sender, true);
  t.after(() => service.shutdown());
  service.setTerminalTarget(sender, { sessionId: "term-1", rendererId: "renderer-1", label: "Main terminal" });

  const signal = new AbortController();
  const context = {
    pluginId: "com.example.synthetic",
    pluginVersion: "1.0.0",
    runtimeId: "runtime-synthetic",
    signal: signal.signal,
    manifest: { features: { required: ["terminal.selection-sharing", "terminal.input-drafts"] } },
    async assertActive() { signal.signal.throwIfAborted(); },
  };

  // Idle service has zero active selection-authority intervals.
  assert.equal(service.terminalSelection.timer, null);

  // Non-terminal interaction dialogs do not arm the selection-authority timer.
  const inputPromise = service.request(assertInteractionRequest({ kind: "input", title: "Plain input" }), context);
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(service.terminalSelection.timer, null);
  const inputPrompt = messages.filter((m) => !m.closed).at(-1);
  await service.respond(sender, { requestId: inputPrompt.requestId, actionToken: inputPrompt.actionToken, action: "cancel" });
  await inputPromise;
  assert.equal(service.terminalSelection.timer, null);

  // Case 1: pending terminal.selection.read arms timer BEFORE issue() (handles.size === 0),
  // and non-event sender.isDestroyed() cancels it on the 1s tick and disarms the timer.
  const share1 = service.request(assertInteractionRequest({ kind: "terminal.selection.read", title: "Share" }), context);
  void share1.catch(() => {});
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(service.terminalSelection.handles.size, 0);
  assert.notEqual(service.terminalSelection.timer, null);
  senderDestroyed = true;
  t.mock.timers.tick(1_000);
  await assert.rejects(share1, /Selected terminal connection changed/);
  assert.equal(service.terminalSelection.timer, null, "timer disarms after pending dialog cancels");

  // Case 2: non-event database.privateOwner revocation cancels a pending selection dialog and disarms.
  senderDestroyed = false;
  const share2 = service.request(assertInteractionRequest({ kind: "terminal.selection.read", title: "Share again" }), context);
  void share2.catch(() => {});
  await new Promise((resolve) => setImmediate(resolve));
  assert.notEqual(service.terminalSelection.timer, null);
  source = OFFICIAL_SOURCE;
  t.mock.timers.tick(1_000);
  await assert.rejects(share2, /Selected terminal connection changed/);
  assert.equal(service.terminalSelection.timer, null);

  // Case 3: cancelling a pending selection dialog disarms; completing it hands off to the handle timer.
  source = LOCAL_SOURCE;
  const share3 = service.request(assertInteractionRequest({ kind: "terminal.selection.read", title: "Cancel me" }), context);
  await new Promise((resolve) => setImmediate(resolve));
  assert.notEqual(service.terminalSelection.timer, null);
  const prompt3 = messages.filter((m) => !m.closed).at(-1);
  await service.respond(sender, { requestId: prompt3.requestId, actionToken: prompt3.actionToken, action: "cancel" });
  assert.deepEqual(await share3, { cancelled: true });
  assert.equal(service.terminalSelection.timer, null);

  const share4 = service.request(assertInteractionRequest({ kind: "terminal.selection.read", title: "Complete me" }), context);
  await new Promise((resolve) => setImmediate(resolve));
  const prompt4 = messages.filter((m) => !m.closed).at(-1);
  await service.respond(sender, { requestId: prompt4.requestId, actionToken: prompt4.actionToken, action: "preview", value: "selected" });
  const preview4 = messages.filter((m) => !m.closed).at(-1);
  await service.respond(sender, { requestId: preview4.requestId, actionToken: preview4.actionToken, action: "submit" });
  const completed = await share4;
  assert.equal(completed.cancelled, false);
  assert.equal(service.terminalSelection.handles.size, 1);
  assert.equal(service.terminalSelection.activeWatches, 0);
  assert.notEqual(service.terminalSelection.timer, null, "timer stays armed for issued handle");
  service.terminalSelection.clearHandles();
  assert.equal(service.terminalSelection.timer, null, "timer disarms once handle is cleared");
});

test("clipboard write supports up to 4 MiB and native file dialogs support open, save, chunked handles, and isolation", async (t) => {
  const fsPromises = require("node:fs/promises");
  const os = require("node:os");
  const path = require("node:path");
  const dir = await fsPromises.mkdtemp(path.join(os.tmpdir(), "netcatty-file-dialog-test-"));
  t.after(() => fsPromises.rm(dir, { recursive: true, force: true }));
  const samplePath = path.join(dir, "demo.sqlite");
  const savePath = path.join(dir, "export.bin");
  const initialBytes = Buffer.from("SQLite format 3\0demo-payload");
  await fsPromises.writeFile(samplePath, initialBytes);

  let nextOpen = { canceled: false, filePaths: [samplePath] };
  let nextSave = { canceled: false, filePath: savePath };
  const f = fixture(t, {
    dialog: {
      showOpenDialog: async () => nextOpen,
      showSaveDialog: async () => nextSave,
    },
  });

  // 1) Large clipboard write (1 MiB) succeeds within the 4 MiB limit.
  const largeText = "SELECT 1;\n".repeat(100_000);
  const clipReq = await f.begin({ kind: "clipboard.write", title: "Copy SQL", text: largeText });
  await f.respond(clipReq.prompt, "submit");
  assert.deepEqual(await clipReq.promise, { cancelled: false, value: true });
  assert.equal(f.writes.at(-1).length, largeText.length);

  // 2) ui.openFile returns basename, data, and opaque handleId without exposing full path.
  const opened = await f.service.openFile({ title: "Open DB", readAs: "bytes" }, f.context);
  assert.equal(opened.cancelled, false);
  assert.equal(opened.name, "demo.sqlite");
  assert.equal(opened.streamed, false);
  assert.equal(JSON.stringify(opened).includes(dir), false);
  assert.deepEqual(Buffer.from(opened.data, "base64"), initialBytes);

  // 3) Re-save back to the exact picked handle without re-prompting (chunked atomic write).
  const part1 = Buffer.from("SQLite format 3\0updated-part-1-");
  const part2 = Buffer.from("updated-part-2");
  await f.service.writeFileHandle({ handleId: opened.handleId, data: part1.toString("base64"), encoding: "base64", mode: "replace", commit: false }, f.context);
  // Before commit, the original file is untouched!
  assert.deepEqual(await fsPromises.readFile(samplePath), initialBytes);
  const commitRes = await f.service.writeFileHandle({ handleId: opened.handleId, data: part2.toString("base64"), encoding: "base64", mode: "append", commit: true }, f.context);
  assert.equal(commitRes.committed, true);
  assert.deepEqual(await fsPromises.readFile(samplePath), Buffer.concat([part1, part2]));

  // 4) Another runtime cannot access this handle.
  await assert.rejects(
    f.service.readFileHandle({ handleId: opened.handleId }, { ...f.context, runtimeId: "other-runtime" }),
    /invalid or closed/,
  );

  // 5) ui.saveFile writes atomically and returns handleId.
  const saved = await f.service.saveFile({
    title: "Save Export",
    defaultName: "export.bin",
    data: Buffer.from("exported-csv").toString("base64"),
    encoding: "base64",
  }, f.context);
  assert.equal(saved.cancelled, false);
  assert.equal(saved.name, "export.bin");
  assert.equal(await fsPromises.readFile(savePath, "utf8"), "exported-csv");

  // 6) Closing handle prevents further reads/writes.
  await f.service.closeFileHandle({ handleId: opened.handleId }, f.context);
  await assert.rejects(f.service.readFileHandle({ handleId: opened.handleId }, f.context), /invalid or closed/);

  // 7) Cancelled file dialog returns { cancelled: true }.
  nextOpen = { canceled: true, filePaths: [] };
  assert.deepEqual(await f.service.openFile({}, f.context), { cancelled: true });
});

test("durable file bindings survive runtime restart without leaking path while keeping raw handleIds ephemeral and scoped", async (t) => {
  const fs = require("node:fs");
  const os = require("node:os");
  const path = require("node:path");
  const { PluginDatabase } = require("./database.cjs");
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "plugin-file-binding-"));
  const dbPath = path.join(dir, "orders.backup");
  const initialBytes = Buffer.from("SQLite format 3\0orders-initial");
  fs.writeFileSync(dbPath, initialBytes);
  t.after(() => { fs.rmSync(dir, { recursive: true, force: true }); });

  const database = new PluginDatabase(path.join(dir, "plugins.db"));
  database.installVersion({
    pluginId: "com.binaricat.database",
    version: "0.3.2",
    manifest: { manifestVersion: 1, id: "com.binaricat.database", name: "Database", version: "0.3.2", permissions: ["ui.interact"] },
    archiveSha256: "a".repeat(64),
    packageRelativePath: "p",
  }, { enable: true });

  const dialog = {
    showOpenDialog: async () => ({ canceled: false, filePaths: [dbPath] }),
    showSaveDialog: async () => ({ canceled: true }),
  };
  const owner = new EventEmitter();
  owner.id = 1;
  owner.isDestroyed = () => false;
  const sender = owner;
  const service1 = new PluginHostInteractionService({
    database,
    permissionEngine: { getMode: () => "allow", onDidRevoke: () => ({ dispose() {} }) },
    quotaManager: { chargeBytes() {} },
    dialog,
    getWindow: () => ({ webContents: sender, isDestroyed: () => false, isVisible: () => true, isFocused: () => true }),
    isLocked: () => false,
  });
  const ctx1 = {
    pluginId: "com.binaricat.database",
    pluginVersion: "0.3.2",
    runtimeId: "runtime-1",
    sourceOwner: "owner-a",
    assertActive: async () => {},
  };

  const opened = await service1.openFile({ title: "Open SQLite", readAs: "bytes" }, ctx1);
  assert.equal(opened.cancelled, false);
  const bound = await service1.bindFileHandle({ handleId: opened.handleId }, ctx1);
  assert.equal(typeof bound.bindingToken, "string");
  assert.equal(JSON.stringify(bound).includes(dir), false);

  // Simulate full host + plugin runtime restart on a new PluginHostInteractionService and runtimeId
  service1.shutdown();
  const service2 = new PluginHostInteractionService({
    database,
    permissionEngine: { getMode: () => "allow", onDidRevoke: () => ({ dispose() {} }) },
    quotaManager: { chargeBytes() {} },
    dialog,
    getWindow: () => ({ webContents: sender, isDestroyed: () => false, isVisible: () => true, isFocused: () => true }),
    isLocked: () => false,
  });
  t.after(() => service2.shutdown());
  const ctx2 = { ...ctx1, runtimeId: "runtime-2" };

  // Ephemeral raw handleId remains dead across restart.
  await assert.rejects(
    service2.readFileHandle({ handleId: opened.handleId }, ctx2),
    /invalid or closed/,
  );

  // Durable binding reopens the exact file with a fresh live handleId without re-prompting.
  const reopened = await service2.reopenFileHandle({ bindingToken: bound.bindingToken, readAs: "bytes" }, ctx2);
  assert.equal(reopened.found, true);
  assert.equal(reopened.name, "orders.backup");
  assert.equal(JSON.stringify(reopened).includes(dir), false);
  assert.deepEqual(Buffer.from(reopened.data, "base64"), initialBytes);
  assert.notEqual(reopened.handleId, opened.handleId);

  // Fresh handleId supports in-place atomic writeFileHandle!
  const updated = Buffer.from("SQLite format 3\0orders-updated");
  await service2.writeFileHandle({
    handleId: reopened.handleId,
    data: updated.toString("base64"),
    encoding: "base64",
    mode: "replace",
    commit: true,
  }, ctx2);
  assert.deepEqual(fs.readFileSync(dbPath), updated);

  // Different pluginId or sourceOwner cannot hijack the binding.
  const otherPlugin = await service2.reopenFileHandle(
    { bindingToken: bound.bindingToken, readAs: "bytes" },
    { ...ctx2, pluginId: "com.other.plugin" },
  );
  assert.deepEqual(otherPlugin, { found: false });
  const otherOwner = await service2.reopenFileHandle(
    { bindingToken: bound.bindingToken, readAs: "bytes" },
    { ...ctx2, sourceOwner: "owner-b" },
  );
  assert.deepEqual(otherOwner, { found: false });

  // Revoking removes it cleanly.
  await service2.revokeFileBinding({ bindingToken: bound.bindingToken }, ctx2);
  assert.deepEqual(
    await service2.reopenFileHandle({ bindingToken: bound.bindingToken, readAs: "bytes" }, ctx2),
    { found: false },
  );

  // Deleting the target file degrades gracefully to { found: false } instead of crashing.
  const bound2 = await service2.bindFileHandle({ handleId: reopened.handleId }, ctx2);
  fs.unlinkSync(dbPath);
  assert.deepEqual(
    await service2.reopenFileHandle({ bindingToken: bound2.bindingToken, readAs: "bytes" }, ctx2),
    { found: false },
  );

  // Revoking ui.interact clears durable file bindings for that plugin.
  let revokeListener;
  const service3 = new PluginHostInteractionService({
    database,
    permissionEngine: {
      getMode: () => "allow",
      onDidRevoke: (listener) => {
        revokeListener = listener;
        return { dispose() {} };
      },
    },
    quotaManager: { chargeBytes() {} },
    dialog,
    getWindow: () => ({ webContents: sender, isDestroyed: () => false, isVisible: () => true, isFocused: () => true }),
    isLocked: () => false,
  });
  t.after(() => service3.shutdown());
  fs.writeFileSync(dbPath, initialBytes);
  const bound3 = await service3.openFile({ readAs: "bytes" }, { ...ctx2, runtimeId: "runtime-3" });
  const durable3 = await service3.bindFileHandle({ handleId: bound3.handleId }, { ...ctx2, runtimeId: "runtime-3" });
  revokeListener({ pluginId: ctx2.pluginId, permission: "clipboard.read" });
  const stillBound = await service3.reopenFileHandle({ bindingToken: durable3.bindingToken, readAs: "bytes" }, { ...ctx2, runtimeId: "runtime-3" });
  assert.equal(stillBound.found, true);
  revokeListener({ pluginId: ctx2.pluginId, permission: "ui.interact" });
  assert.deepEqual(
    await service3.reopenFileHandle({ bindingToken: durable3.bindingToken, readAs: "bytes" }, { ...ctx2, runtimeId: "runtime-3" }),
    { found: false },
  );
  database.close();
});

test("stream endpoint and TLS certificate confirmation prompts return approval and remember choice", async (t) => {
  const f = fixture(t);
  const streamPromise = f.service.request({
    kind: "network.stream.confirm",
    endpoint: "tcp://127.0.0.1:5432",
    host: "127.0.0.1",
    port: 5432,
    transport: "tcp",
    isLocal: true,
  }, f.context);
  await new Promise((resolve) => setImmediate(resolve));
  const streamPrompt = f.messages.filter((m) => !m.closed).at(-1);
  await f.service.respond(f.sender, { requestId: streamPrompt.requestId, actionToken: streamPrompt.actionToken, action: "submit", remember: true });
  assert.deepEqual(await streamPromise, { cancelled: false, approved: true, remember: true });

  const tlsPromise = f.service.request({
    kind: "network.stream.tlsConfirm",
    endpoint: "tcp://127.0.0.1:5432",
    fingerprint256: "AA:BB:CC",
    subject: "CN=postgres",
    issuer: "CN=postgres",
    validTo: "2030-01-01",
    reason: "DEPTH_ZERO_SELF_SIGNED_CERT",
  }, f.context);
  await new Promise((resolve) => setImmediate(resolve));
  const tlsPrompt = f.messages.filter((m) => !m.closed).at(-1);
  await f.service.respond(f.sender, { requestId: tlsPrompt.requestId, actionToken: tlsPrompt.actionToken, action: "submit", remember: false });
  assert.deepEqual(await tlsPromise, { cancelled: false, approved: true, remember: false });
});
