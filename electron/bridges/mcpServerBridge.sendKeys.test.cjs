"use strict";

require("./cliDiscoveryTestIsolation.cjs").isolateCliDiscoveryFile();

const assert = require("node:assert/strict");
const { EventEmitter } = require("node:events");
const test = require("node:test");

const tick = () => new Promise((resolve) => setImmediate(resolve));

function loadFreshBridge() {
  const bridgePath = require.resolve("./mcpServerBridge.cjs");
  delete require.cache[bridgePath];
  return require("./mcpServerBridge.cjs");
}

/**
 * Real bridge with one worker-hosted SSH session and a fake renderer that
 * records key sends and answers screen reads.
 */
function createBridge({ mode = "auto", enabled = true, chat = "chat-1" } = {}) {
  const sends = [];
  const bridge = loadFreshBridge();
  bridge.init({
    sessions: new Map(),
    electronModule: null,
    terminalWorkerManager: {
      send() {},
      request(channel) {
        if (channel === "netcatty:ai:shellReadiness") return Promise.resolve({ ok: true, found: true, transferActive: false });
        return Promise.reject(new Error(`unexpected worker request: ${channel}`));
      },
    },
  });
  bridge.setVaultAgentInvoker(async (op, params) => {
    if (op === "terminal.sendKeys") {
      sends.push(params);
      return { ok: true, sent: params.actions.length, echo: "\"y\" Enter" };
    }
    if (op === "terminal.readContext") return { ok: true, content: "Continue? [Y/n] y\n$ ", alternateScreen: false };
    return { ok: false, error: `unexpected renderer op: ${op}` };
  });
  bridge.setPermissionMode(mode);
  bridge.setSendKeysEnabled(enabled);
  bridge.updateSessionMetadata([
    { sessionId: "ssh-1", hostname: "host1.example", label: "web1", protocol: "ssh", connected: true },
  ], chat);
  return { bridge, sends, chat };
}

function captureApprovals(bridge) {
  const requests = [];
  bridge.setMainWindowGetter(() => ({
    isDestroyed: () => false,
    webContents: {
      id: 1,
      isDestroyed: () => false,
      send(channel, payload) {
        if (channel === "netcatty:ai:mcp:approval-request") requests.push(payload);
      },
    },
  }));
  return requests;
}

const keys = (chatSessionId) => ({
  sessionId: "ssh-1",
  actions: [{ type: "type", text: "y" }, { type: "key", key: "Enter" }],
  chatSessionId,
});

test("auto mode sends the keys through the owning renderer and returns the screen", async () => {
  const { bridge, sends, chat } = createBridge();
  const result = await bridge.dispatchBuiltinRpc("netcatty/sendKeys", keys(chat));
  assert.equal(result.ok, true);
  assert.equal(result.echo, "\"y\" Enter");
  assert.match(result.screen.content, /\[Y\/n\] y/);
  assert.equal(sends.length, 1);
  assert.deepEqual(sends[0].actions, keys(chat).actions);
});

test("with the Safety setting off nothing is sent and no approval is requested", async () => {
  const { bridge, sends, chat } = createBridge({ mode: "confirm", enabled: false });
  const approvals = captureApprovals(bridge);
  const result = await bridge.dispatchBuiltinRpc("netcatty/sendKeys", keys(chat));
  assert.equal(result.ok, false);
  assert.equal(result.code, "SEND_KEYS_DISABLED");
  assert.equal(approvals.length, 0);
  assert.equal(sends.length, 0);
});

test("observer mode refuses even with a remembered grant", async () => {
  const { bridge, sends, chat } = createBridge({ mode: "observer" });
  bridge.setPermissionGrants([{ id: "g1", capabilityId: "terminal.sendKeys", sessionPattern: "*", createdAt: Date.now() }]);
  const result = await bridge.dispatchBuiltinRpc("netcatty/sendKeys", keys(chat));
  assert.equal(result.ok, false);
  assert.match(result.error, /observer/);
  assert.equal(sends.length, 0);
});

test("confirm mode asks with a fresh-only card and sends only after approval", async () => {
  const { bridge, sends, chat } = createBridge({ mode: "confirm" });
  const approvals = captureApprovals(bridge);
  const pending = bridge.dispatchBuiltinRpc("netcatty/sendKeys", keys(chat));
  await tick();
  assert.equal(approvals.length, 1);
  assert.equal(approvals[0].toolName, "netcatty/sendKeys");
  assert.equal(approvals[0].requireFresh, true, "the card must not offer always/host/session grants");
  assert.equal(approvals[0].allowSession, false);
  assert.equal(sends.length, 0, "nothing is sent before approval");
  bridge.resolveApprovalFromRenderer(approvals[0].approvalId, true);
  assert.equal((await pending).ok, true);
  assert.equal(sends.length, 1);
});

test("a denied approval sends nothing", async () => {
  const { bridge, sends, chat } = createBridge({ mode: "confirm" });
  const approvals = captureApprovals(bridge);
  const pending = bridge.dispatchBuiltinRpc("netcatty/sendKeys", keys(chat));
  await tick();
  bridge.resolveApprovalFromRenderer(approvals[0].approvalId, false);
  const result = await pending;
  assert.equal(result.ok, false);
  assert.match(result.error, /denied/i);
  assert.equal(sends.length, 0);
});

test("remembered grants (tool-wide or host-wide) never skip the approval", async () => {
  const { bridge, sends, chat } = createBridge({ mode: "confirm" });
  const approvals = captureApprovals(bridge);
  bridge.setPermissionGrants([
    { id: "g1", capabilityId: "terminal.sendKeys", sessionPattern: "*", createdAt: Date.now() },
    { id: "g2", capabilityId: "*", sessionPattern: "*", createdAt: Date.now() },
  ]);
  const pending = bridge.dispatchBuiltinRpc("netcatty/sendKeys", keys(chat));
  await tick();
  assert.equal(approvals.length, 1, "approval is still required");
  assert.equal(sends.length, 0);
  bridge.resolveApprovalFromRenderer(approvals[0].approvalId, true);
  assert.equal((await pending).ok, true);
});

test("an external client's 'allow for this session' never covers terminal_send_keys", async () => {
  const chat = require("../cli/externalMcpDiscoveryPath.cjs").EXTERNAL_MCP_CHAT_SESSION_ID;
  const { bridge, sends } = createBridge({ mode: "confirm", chat });
  const socket = new EventEmitter();
  socket.destroyed = false;
  bridge.setExternalMcpHooks({ isEnabled: () => true, recordActivity() {} });
  bridge.attachExternalMcpClient(socket);
  const approvals = captureApprovals(bridge);

  // An ordinary write from this client is offered, and given, session approval.
  bridge.setVaultAgentInvoker(async (op, params) => {
    if (op === "terminal.sendKeys") { sends.push(params); return { ok: true, sent: 1, echo: "q" }; }
    if (op === "terminal.readContext") return { ok: true, content: "$ " };
    return { ok: true };
  });
  const first = bridge.dispatchBuiltinRpc("netcatty/sendKeys", keys(chat), { externalSocket: socket });
  await tick();
  assert.equal(approvals.length, 1);
  assert.equal(approvals[0].allowSession, false, "no session option is offered for keystrokes");
  // Even a session-scoped answer is treated as one-off.
  bridge.resolveApprovalFromRenderer(approvals[0].approvalId, true, "session");
  assert.equal((await first).ok, true);

  const second = bridge.dispatchBuiltinRpc("netcatty/sendKeys", keys(chat), { externalSocket: socket });
  await tick();
  assert.equal(approvals.length, 2, "the next call asks again");
  bridge.resolveApprovalFromRenderer(approvals[1].approvalId, false);
  assert.equal((await second).ok, false);
  assert.equal(sends.length, 1);
});

test("no command can start on the session while a send is in progress", async () => {
  const { bridge, chat } = createBridge();
  let finishSend;
  bridge.setVaultAgentInvoker(async (op) => {
    if (op === "terminal.sendKeys") {
      await new Promise((resolve) => { finishSend = resolve; });
      return { ok: true, sent: 1, echo: "q" };
    }
    if (op === "terminal.readContext") return { ok: true, content: "$ " };
    return { ok: false, error: `unexpected renderer op: ${op}` };
  });
  const sending = bridge.dispatchBuiltinRpc("netcatty/sendKeys", keys(chat));
  while (!finishSend) await tick();

  assert.match(bridge.getSessionBusyError("ssh-1")?.error ?? "", /terminal_send_keys call in progress/);
  const exec = await bridge.dispatchBuiltinRpc("netcatty/exec", { sessionId: "ssh-1", command: "uptime", chatSessionId: chat });
  assert.equal(exec.ok, false);
  assert.match(exec.error, /terminal_send_keys call in progress/);

  finishSend();
  assert.equal((await sending).ok, true);
  assert.equal(bridge.getSessionBusyError("ssh-1"), null, "the session is free again");
});

test("no keys are sent while a terminal_start waits for approval on the session", async () => {
  const { bridge, sends, chat } = createBridge({ mode: "confirm" });
  const approvals = captureApprovals(bridge);
  const start = bridge.dispatchBuiltinRpc("netcatty/jobStart", { sessionId: "ssh-1", command: "apt upgrade", chatSessionId: chat });
  await tick();
  assert.equal(approvals.length, 1, "terminal_start is waiting for approval");

  const send = bridge.dispatchBuiltinRpc("netcatty/sendKeys", keys(chat));
  await tick();
  bridge.resolveApprovalFromRenderer(approvals[1].approvalId, true);
  const result = await send;
  assert.equal(result.code, "SESSION_BUSY");
  assert.match(result.error, /awaiting approval or starting/);
  assert.equal(sends.length, 0);

  bridge.resolveApprovalFromRenderer(approvals[0].approvalId, false);
  await start;
});

test("plugin-delegated agents are refused even when their delegation lists the tool", async () => {
  const { randomUUID } = require("node:crypto");
  const chat = `plugin-agent:${randomUUID()}`;
  const turnTag = randomUUID();
  const { bridge, sends } = createBridge({ chat });
  const registration = bridge.registerPluginAgentDelegation(chat, {
    senderId: 7, turnTag, tools: ["terminal_send_keys"], assertCurrent() {},
    dispatch: (_method, _params, execute) => execute(),
  });
  try {
    const result = await bridge.dispatchBuiltinRpc("netcatty/sendKeys", keys(chat), { trustedAgentSenderId: 7, trustedAgentTurnTag: turnTag });
    assert.equal(result.ok, false);
    assert.match(result.error, /not available to this client/);
    assert.equal(sends.length, 0);
  } finally {
    registration.dispose();
  }
});

test("a client already given 'allow for this session' by an ordinary approval is still asked", async () => {
  const chat = require("../cli/externalMcpDiscoveryPath.cjs").EXTERNAL_MCP_CHAT_SESSION_ID;
  const { bridge, sends } = createBridge({ mode: "confirm", chat });
  const socket = new EventEmitter();
  socket.destroyed = false;
  bridge.setExternalMcpHooks({ isEnabled: () => true, recordActivity() {} });
  bridge.attachExternalMcpClient(socket);
  const approvals = captureApprovals(bridge);

  // An ordinary write offers session approval; the user grants it.
  const exec = bridge.dispatchBuiltinRpc("netcatty/exec", { sessionId: "ssh-1", command: "uptime", chatSessionId: chat }, { externalSocket: socket });
  await tick();
  assert.equal(approvals.length, 1);
  assert.equal(approvals[0].allowSession, true);
  bridge.resolveApprovalFromRenderer(approvals[0].approvalId, true, "session");
  await exec;

  const send = bridge.dispatchBuiltinRpc("netcatty/sendKeys", keys(chat), { externalSocket: socket });
  await tick();
  assert.equal(approvals.length, 2, "send-keys still asks");
  assert.equal(sends.length, 0);
  bridge.resolveApprovalFromRenderer(approvals[1].approvalId, false);
  assert.equal((await send).ok, false);
});

test("managed chats get the send-keys flag only while the setting is on", () => {
  const { bridge } = createBridge({ enabled: true });
  const flag = () => bridge.buildMcpServerConfig(4010, [], "chat-1").env.find((entry) => entry.name === "NETCATTY_MCP_SEND_KEYS")?.value;
  assert.equal(flag(), "1");
  bridge.setSendKeysEnabled(false);
  assert.equal(flag(), undefined);
});

test("stopping the chat (session.cancel) tells the renderer to drop the keys still to be sent", async () => {
  const { bridge, chat } = createBridge();
  const ops = [];
  let finishSend;
  bridge.setVaultAgentInvoker(async (op, params) => {
    ops.push({ op, params });
    if (op === "terminal.sendKeys") {
      await new Promise((resolve) => { finishSend = resolve; });
      return { ok: false, code: "CANCELLED", sent: 1, error: "Stopped after 1 key(s): the chat was stopped." };
    }
    if (op === "terminal.readContext") return { ok: true, content: "$ " };
    return { ok: true };
  });
  const sending = bridge.dispatchBuiltinRpc("netcatty/sendKeys", keys(chat));
  while (!finishSend) await tick();
  bridge.applyChatSessionCancelled(chat, true);
  assert.deepEqual(ops.find((entry) => entry.op === "terminal.sendKeys.cancel")?.params, { sessionId: "ssh-1" });
  finishSend();
  const result = await sending;
  assert.equal(result.code, "CANCELLED");
  assert.equal(result.sent, 1);
  bridge.applyChatSessionCancelled(chat, false);
});

test("the catalog marks terminal_send_keys fresh-only and MCP-only", () => {
  const capability = require("../capabilities/registry.cjs").getCapabilityByRpcMethod("netcatty/sendKeys", "builtin");
  assert.equal(capability.id, "terminal.sendKeys");
  assert.equal(capability.policy.requiresFreshApproval, true);
  assert.equal(capability.surfaces.cli, undefined, "no CLI surface");
  assert.equal(capability.surfaces.public, undefined, "no public surface");
});
