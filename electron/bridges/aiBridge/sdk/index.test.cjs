const test = require("node:test");
const assert = require("node:assert/strict");
const {
  getDriver,
  listBackends,
  hasCodebuddyQueryOnlyOptions,
} = require("./index.cjs");
const { codebuddySessionManager } = require("./codebuddySessionManager.cjs");
const mimoDriver = require("./mimoDriver.cjs");

test("registry exposes SDK backends", () => {
  assert.deepEqual(listBackends().sort(), ["agy", "claude", "codebuddy", "codex", "copilot", "cursor", "grok", "mimo", "opencode"]);
});

test("getDriver returns a driver with runTurn", () => {
  for (const key of ["agy", "claude", "codebuddy", "codex", "copilot", "cursor", "grok", "mimo", "opencode"]) {
    const d = getDriver(key);
    assert.equal(typeof d.runTurn, "function", `${key} must expose runTurn`);
  }
});

test("getDriver throws on unknown backend", () => {
  assert.throws(() => getDriver("gemini"), /No SDK driver registered for backend: gemini/);
});

test("SDK drivers expose listModels; codex returns [] (no catalog)", async () => {
  for (const key of ["agy", "claude", "codebuddy", "codex", "copilot", "cursor", "grok", "mimo", "opencode"]) {
    assert.equal(typeof getDriver(key).listModels, "function", `${key} must expose listModels`);
  }
  assert.deepEqual(await getDriver("codex").listModels({}), []);
});

test("MiMo driver receives Netcatty permission mode and approval bridge", async () => {
  const original = mimoDriver.runMimoTurn;
  let received;
  const approve = async () => true;
  const clear = () => {};
  mimoDriver.runMimoTurn = async (options) => { received = options; return { sessionId: "sess-1" }; };
  try {
    await getDriver("mimo").runTurn({ permissionMode: "confirm", chatSessionId: "chat-1", requestApprovalFromRenderer: approve, clearPendingApprovals: clear });
    assert.equal(received.permissionMode, "confirm");
    assert.equal(received.chatSessionId, "chat-1");
    assert.equal(received.requestApprovalFromRenderer, approve);
    assert.equal(received.clearPendingApprovals, clear);
  } finally {
    mimoDriver.runMimoTurn = original;
  }
});

test("Grok ACP receives the chat-scoped review bridge only for non-delegated turns", async () => {
  const driver = require("./grokAcpDriver.cjs");
  const original = driver.runGrokAcpTurn;
  let received;
  const review = async () => true;
  driver.runGrokAcpTurn = async (options) => { received = options; };
  try {
    const options = { chatSessionId: "chat-1", requestApprovalFromRenderer: review };
    await getDriver("grok").runTurn(options);
    assert.equal(received.chatSessionId, "chat-1");
    assert.equal(received.requestApprovalFromRenderer, review);
    await getDriver("grok").runTurn({ ...options, delegatedAgent: true });
    assert.equal(received.requestApprovalFromRenderer, undefined);
  } finally {
    driver.runGrokAcpTurn = original;
  }
});

test("CodeBuddy keeps V2 for SessionOptions fields and falls back for query-only fields", () => {
  assert.equal(hasCodebuddyQueryOnlyOptions({
    agents: { reviewer: { description: "Reviews changes", prompt: "Review" } },
    thinking: { type: "adaptive" },
    effort: "high",
  }), false);
  assert.equal(hasCodebuddyQueryOnlyOptions({ maxBudgetUsd: 1 }), true);
  assert.equal(hasCodebuddyQueryOnlyOptions({ sandbox: { enabled: true } }), true);
  assert.equal(hasCodebuddyQueryOnlyOptions({ sandbox: { enabled: false } }), false);
  assert.equal(hasCodebuddyQueryOnlyOptions({ fallbackModel: "fallback" }), true);
  assert.equal(hasCodebuddyQueryOnlyOptions({ enableFileCheckpointing: false }), false);
  assert.equal(hasCodebuddyQueryOnlyOptions({ outputFormat: { type: "json_schema" } }), true);
});

test("CodeBuddy forwards MCP isolation and the explicit bypass opt-in to V2 sessions", async () => {
  const originalRunTurn = codebuddySessionManager.runTurn;
  let capturedSessionOptions;
  codebuddySessionManager.runTurn = async ({ sessionOptions }) => {
    capturedSessionOptions = sessionOptions;
    return { sessionId: "v2-session", usedV2: true };
  };

  try {
    const result = await getDriver("codebuddy").runTurn({
      chatSessionId: "chat-1",
      prompt: "hello",
      attachments: [],
      cwd: "/tmp",
      env: {},
      injectedMcpServers: [{ name: "netcatty", command: "/app/mcp" }],
      permissionMode: "auto",
      toolIntegrationMode: "mcp",
      emitter: {},
    });

    assert.deepEqual(capturedSessionOptions.extraArgs, {
      "dangerously-skip-permissions": null,
    });
    assert.equal(capturedSessionOptions.permissionMode, "bypassPermissions");
    assert.deepEqual(capturedSessionOptions.settingSources, []);
    assert.equal(capturedSessionOptions.strictMcpConfig, true);
    assert.deepEqual(capturedSessionOptions.tools, []);
    assert.equal(capturedSessionOptions.mcpServers.netcatty.defer_loading, false);
    assert.deepEqual(result, { sessionId: "v2-session", usedV2: true });
  } finally {
    codebuddySessionManager.runTurn = originalRunTurn;
  }
});


test("Copilot registry catalog uses the configured profile environment", async (t) => {
  const copilotDriver = require("./copilotDriver.cjs");
  const original = copilotDriver.listCopilotModels;
  let receivedEnv;
  const sdkModule = {
    CopilotClient: class {
      constructor(options) { receivedEnv = options.env; }
      async start() {}
      async listModels() { return [{ id: receivedEnv?.GH_TOKEN === "fixture-account" ? "profile-model" : "process-model" }]; }
      async stop() {}
    },
    RuntimeConnection: { forStdio: () => ({}) },
  };
  t.mock.method(copilotDriver, "listCopilotModels", (options) => original({ ...options, sdkModule }));
  const env = { GH_TOKEN: "fixture-account", GH_CONFIG_DIR: "/fixture/profile" };
  const models = await getDriver("copilot").listModels({ binPath: "/fixture/copilot", env });
  assert.deepEqual(models, [{ id: "profile-model", name: "profile-model" }]);
  assert.deepEqual(receivedEnv, env);
});

test("registry forwards the same live session guard to every prompt driver", async (t) => {
  const assertSessionValid = () => {};
  const cases = [
    ["claude", "./claudeDriver.cjs", "runClaudeTurn", {}],
    ["codex", "./codexDriver.cjs", "runCodexTurn", {}],
    ["copilot", "./copilotDriver.cjs", "runCopilotTurn", {}],
    ["cursor", "./cursorDriver.cjs", "runCursorTurn", {}],
    ["cursor", "./cursorCliDriver.cjs", "runCursorCliTurn", { cursorAuthMode: "cli-login" }],
    ["codebuddy", "./codebuddyDriver.cjs", "runCodebuddyTurn", { maxBudgetUsd: 1 }],
    ["opencode", "./opencodeDriver.cjs", "runOpenCodeTurn", {}],
    ["grok", "./grokAcpDriver.cjs", "runGrokAcpTurn", {}],
    ["grok", "./grokDriver.cjs", "runGrokTurn", { grokRuntime: "streaming-json" }],
    ["mimo", "./mimoDriver.cjs", "runMimoTurn", {}],
  ];
  for (const [backend, modulePath, method, extra] of cases) {
    const driver = require(modulePath);
    let received;
    t.mock.method(driver, method, async (context) => { received = context; return {}; });
    await getDriver(backend).runTurn({
      prompt: "hello", emitter: {}, env: {}, assertSessionValid, ...extra,
    });
    assert.equal(received.assertSessionValid, assertSessionValid, method);
  }
  let received;
  t.mock.method(codebuddySessionManager, "runTurn", async (context) => { received = context; return {}; });
  await getDriver("codebuddy").runTurn({ prompt: "hello", emitter: {}, env: {}, assertSessionValid });
  assert.equal(received.assertSessionValid, assertSessionValid, "CodeBuddy V2");
});

test("Antigravity receives the protected resume history and the native approval bridge", async () => {
  const agy = require("./agyAcpDriver.cjs");
  const original = agy.runAgyAcpTurn;
  let options;
  agy.runAgyAcpTurn = async (context) => { options = context; };
  try {
    const approve = async () => false;
    const clear = () => {};
    await getDriver("agy").runTurn({
      historySeed: "prior protected messages", chatSessionId: "chat",
      requestApprovalFromRenderer: approve, clearPendingApprovals: clear,
    });
    assert.equal(options.historySeed, "prior protected messages");
    assert.equal(options.chatSessionId, "chat");
    assert.equal(options.requestApprovalFromRenderer, approve);
    assert.equal(options.clearPendingApprovals, clear);
  } finally {
    agy.runAgyAcpTurn = original;
  }
});
