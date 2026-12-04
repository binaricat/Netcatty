"use strict";

const { test } = require("node:test");
const assert = require("node:assert/strict");
const net = require("node:net");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { Client } = require("@modelcontextprotocol/sdk/client/index.js");
const { StdioClientTransport } = require("@modelcontextprotocol/sdk/client/stdio.js");

/** Fake Netcatty bridge speaking newline-delimited JSON-RPC, like the real TCP host. */
async function startFakeBridge() {
  const calls = [];
  const sockets = new Set();
  const server = net.createServer((socket) => {
    sockets.add(socket);
    socket.on("close", () => sockets.delete(socket));
    let buffer = "";
    socket.setEncoding("utf8");
    socket.on("data", (chunk) => {
      buffer += chunk;
      while (buffer.includes("\n")) {
        const end = buffer.indexOf("\n");
        const { id, method, params } = JSON.parse(buffer.slice(0, end));
        buffer = buffer.slice(end + 1);
        calls.push({ method, params });
        const result = method === "netcatty/sendKeys"
          ? { ok: true, sessionId: params.sessionId, sent: 2, echo: "\"y\" Enter", screen: { ok: true, content: "$ ", alternateScreen: false } }
          : { ok: true };
        socket.write(`${JSON.stringify({ jsonrpc: "2.0", id, result })}\n`);
      }
    });
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  return {
    calls,
    port: server.address().port,
    async close() {
      for (const socket of sockets) socket.destroy();
      await new Promise((resolve) => server.close(resolve));
    },
  };
}

/** Spawn an MCP server over stdio; `env` overrides are applied to a clean copy. */
async function spawnServer(script, env) {
  const childEnv = { ...process.env, ...env };
  for (const name of ["NETCATTY_EXTERNAL_MCP_DISCOVERY_FILE", "NETCATTY_MCP_SEND_KEYS", "NETCATTY_MCP_DELEGATED_TOOLS"]) {
    if (!(name in env)) delete childEnv[name];
  }
  const client = new Client({ name: "send-keys-wire-test", version: "1" });
  await client.connect(new StdioClientTransport({
    command: process.execPath,
    args: [path.join(__dirname, script)],
    env: childEnv,
    stderr: "pipe",
  }));
  return client;
}

const toolNames = async (client) => (await client.listTools()).tools.map((tool) => tool.name);

async function waitForTool(client, present) {
  const deadline = Date.now() + 8000;
  while (Date.now() < deadline) {
    if ((await toolNames(client)).includes("terminal_send_keys") === present) return;
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  assert.fail(`terminal_send_keys never became ${present ? "listed" : "hidden"}`);
}

const ACTIONS = [{ type: "type", text: "y" }, { type: "key", key: "Enter" }];

test("external stdio: follows the discovery flag live, and calls reach the bridge", async () => {
  const bridge = await startFakeBridge();
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-send-keys-wire-"));
  const discovery = path.join(tmp, "discovery.json");
  const writeDiscovery = (sendKeysEnabled) => fs.writeFileSync(discovery, JSON.stringify({
    port: bridge.port, token: "synthetic-test-auth", permissionMode: "confirm", sendKeysEnabled,
  }));
  writeDiscovery(false);
  const client = await spawnServer("netcatty-external-mcp-server.cjs", { NETCATTY_EXTERNAL_MCP_DISCOVERY_FILE: discovery });
  try {
    assert.equal((await toolNames(client)).includes("terminal_send_keys"), false, "hidden while the setting is off");

    writeDiscovery(true);
    await waitForTool(client, true);
    const result = await client.callTool({ name: "terminal_send_keys", arguments: { sessionId: "s1", actions: ACTIONS } });
    assert.notEqual(result.isError, true);
    assert.match(result.content[0].text, /^Sent: "y" Enter\nScreen:\n\$/);
    const sent = bridge.calls.filter((call) => call.method === "netcatty/sendKeys");
    assert.equal(sent.length, 1);
    assert.deepEqual(sent[0].params.actions, ACTIONS);

    writeDiscovery(false);
    await waitForTool(client, false);
  } finally {
    await client.close();
    await bridge.close();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test("managed chats: listed only with the spawn-time flag", async () => {
  const bridge = await startFakeBridge();
  const managed = { NETCATTY_MCP_PORT: String(bridge.port), NETCATTY_MCP_TOKEN: "synthetic-test-auth", NETCATTY_MCP_CHAT_SESSION_ID: "chat-1" };
  const off = await spawnServer("netcatty-mcp-server.cjs", managed);
  const on = await spawnServer("netcatty-mcp-server.cjs", { ...managed, NETCATTY_MCP_SEND_KEYS: "1" });
  try {
    assert.equal((await toolNames(off)).includes("terminal_send_keys"), false);
    assert.equal((await toolNames(on)).includes("terminal_send_keys"), true);
  } finally {
    await off.close();
    await on.close();
    await bridge.close();
  }
});

test("delegated agents never send keys, even if listed and the managed flag is set", async () => {
  const bridge = await startFakeBridge();
  const client = await spawnServer("netcatty-mcp-server.cjs", {
    NETCATTY_MCP_PORT: String(bridge.port),
    NETCATTY_MCP_TOKEN: "synthetic-test-auth",
    NETCATTY_MCP_CHAT_SESSION_ID: "plugin-agent:synthetic",
    NETCATTY_MCP_SEND_KEYS: "1",
    NETCATTY_MCP_DELEGATED_TOOLS: JSON.stringify(["terminal_send_keys"]),
  });
  try {
    const result = await client.callTool({ name: "terminal_send_keys", arguments: { sessionId: "s1", actions: ACTIONS } });
    assert.equal(result.isError, true);
    assert.match(result.content[0].text, /disabled/);
    assert.equal(bridge.calls.some((call) => call.method === "netcatty/sendKeys"), false);
  } finally {
    await client.close();
    await bridge.close();
  }
});
