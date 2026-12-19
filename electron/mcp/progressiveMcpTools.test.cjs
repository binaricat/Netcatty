"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const { Client } = require("@modelcontextprotocol/sdk/client/index.js");
const { InMemoryTransport } = require("@modelcontextprotocol/sdk/inMemory.js");
const { McpServer } = require("@modelcontextprotocol/sdk/server/mcp.js");
const { ToolListChangedNotificationSchema } = require("@modelcontextprotocol/sdk/types.js");

const { listMcpTools } = require("../capabilities/codegen/toolSurfaces.cjs");
const {
  CORE_MCP_TOOL_NAMES,
  OPTIONAL_CORE_MCP_TOOL_NAMES,
  DEFERRED_MCP_TOOLSETS,
  LOADABLE_MCP_TOOLSET_NAMES,
  MCP_TOOL_LOADER_NAME,
  buildProgressiveMcpCatalog,
  registerProgressiveMcpTools,
} = require("./progressiveMcpTools.cjs");

function createFakeServer() {
  const registrations = [];
  const handlers = new Map();
  return {
    registrations,
    handlers,
    tool(name, _description, schemaOrHandler, maybeHandler) {
      if (handlers.has(name)) throw new Error(`Tool ${name} is already registered`);
      const handler = typeof schemaOrHandler === "function" ? schemaOrHandler : maybeHandler;
      registrations.push(name);
      handlers.set(name, handler);
      return {
        enabled: true,
        remove() {
          handlers.delete(name);
          registrations.splice(registrations.indexOf(name), 1);
        },
      };
    },
  };
}

function createDeps() {
  return {
    rpcCall: async () => ({ ok: true }),
    scopeParams: {},
    guardWriteOperation: () => null,
    catalogDescription: (_name, fallback) => fallback,
  };
}

function readTextResult(result) {
  return JSON.parse(result.content[0].text);
}

test("progressive MCP catalog assigns every non-core catalog tool exactly once", () => {
  const allNames = listMcpTools().map(tool => tool.mcpTool);
  const deferredNames = Object.values(DEFERRED_MCP_TOOLSETS).flat();

  assert.deepEqual(CORE_MCP_TOOL_NAMES, [
    "get_environment",
    "session_close",
    "terminal_execute",
    "terminal_start",
    "terminal_poll",
    "terminal_stop",
    "sftp_list",
    "sftp_read_file",
    "sftp_write_file",
    "sftp_download",
    "sftp_upload",
    "vault_hosts_list",
    "host_open",
    "terminal_read_context",
  ]);
  assert.equal(new Set(deferredNames).size, deferredNames.length);
  assert.deepEqual(OPTIONAL_CORE_MCP_TOOL_NAMES, ["terminal_send_keys"]);
  assert.deepEqual(
    new Set([...CORE_MCP_TOOL_NAMES, ...OPTIONAL_CORE_MCP_TOOL_NAMES, ...deferredNames]),
    new Set(allNames),
  );
  assert.doesNotThrow(() => buildProgressiveMcpCatalog());
});

test("remote desktop screen reading is deferred rather than core", () => {
  assert.deepEqual(DEFERRED_MCP_TOOLSETS.remote_desktop, ["remote_desktop_read_screen"]);
  assert.equal(CORE_MCP_TOOL_NAMES.includes("remote_desktop_read_screen"), false);
});

test("progressive MCP registration initially exposes exactly 15 core tools", () => {
  const server = createFakeServer();
  const result = registerProgressiveMcpTools(server, createDeps());

  assert.equal(result.initialToolCount, 15);
  assert.equal(server.registrations.length, 15);
  assert.deepEqual(
    new Set(server.registrations),
    new Set([MCP_TOOL_LOADER_NAME, ...CORE_MCP_TOOL_NAMES]),
  );
});

test("loading a deferred MCP toolset is selective and idempotent", async () => {
  const server = createFakeServer();
  registerProgressiveMcpTools(server, createDeps());
  const loadTools = server.handlers.get(MCP_TOOL_LOADER_NAME);

  const first = readTextResult(await loadTools({ toolset: "attachments" }));
  assert.deepEqual(first.newlyLoaded, DEFERRED_MCP_TOOLSETS.attachments);
  assert.deepEqual(first.alreadyLoaded, []);
  assert.equal(server.registrations.length, 17);
  assert.equal(server.handlers.has("scripts_list"), false);

  const second = readTextResult(await loadTools({ toolset: "attachments" }));
  assert.deepEqual(second.newlyLoaded, []);
  assert.deepEqual(second.alreadyLoaded, DEFERRED_MCP_TOOLSETS.attachments);
  assert.equal(server.registrations.length, 17);
});

test("loading all makes every catalog MCP tool available", async () => {
  const server = createFakeServer();
  registerProgressiveMcpTools(server, createDeps());
  const loadTools = server.handlers.get(MCP_TOOL_LOADER_NAME);

  await loadTools({ toolset: "vault_notes" });
  const result = readTextResult(await loadTools({ toolset: "all" }));
  // Setting-gated tools never load through the loader.
  const catalogNames = listMcpTools()
    .map(tool => tool.mcpTool)
    .filter(name => !OPTIONAL_CORE_MCP_TOOL_NAMES.includes(name));

  assert.deepEqual(result.alreadyLoaded, DEFERRED_MCP_TOOLSETS.vault_notes);
  assert.equal(result.loadedCatalogToolCount, catalogNames.length);
  assert.equal(result.visibleToolCount, catalogNames.length + 1);
  assert.equal(result.remainingCatalogToolCount, 0);
  assert.equal(server.handlers.has("remote_desktop_read_screen"), true);
  assert.deepEqual(
    new Set(server.registrations),
    new Set([MCP_TOOL_LOADER_NAME, ...catalogNames]),
  );
});

test("MCP clients receive the updated tool list without reconnecting", async () => {
  const server = new McpServer({ name: "progressive-test", version: "1.0.0" });
  registerProgressiveMcpTools(server, createDeps());

  const client = new Client({ name: "progressive-test-client", version: "1.0.0" });
  let listChangedNotifications = 0;
  client.setNotificationHandler(ToolListChangedNotificationSchema, () => {
    listChangedNotifications += 1;
  });

  const [clientTransport, serverTransport] = InMemoryTransport.createLinkedPair();
  await server.connect(serverTransport);
  await client.connect(clientTransport);

  try {
    const initial = await client.listTools();
    assert.equal(initial.tools.length, 15);
    assert.equal(initial.tools.some(tool => tool.name === "list_attachments"), false);

    await client.callTool({
      name: MCP_TOOL_LOADER_NAME,
      arguments: { toolset: "attachments" },
    });

    const updated = await client.listTools();
    assert.ok(listChangedNotifications >= 1);
    assert.equal(updated.tools.length, 17);
    assert.equal(updated.tools.some(tool => tool.name === "list_attachments"), true);
    assert.equal(updated.tools.some(tool => tool.name === "read_attachment"), true);
  } finally {
    await client.close();
  }
});

test("the loader description names every toolset", () => {
  const server = createFakeServer();
  let description = "";
  const register = server.tool.bind(server);
  server.tool = (name, desc, ...rest) => {
    if (name === MCP_TOOL_LOADER_NAME) description = desc;
    return register(name, desc, ...rest);
  };
  registerProgressiveMcpTools(server, createDeps());
  assert.ok(description, "loader registered");
  for (const toolset of LOADABLE_MCP_TOOLSET_NAMES) {
    assert.match(description, new RegExp(`\\b${toolset}\\b`), toolset);
  }
});

test("terminal_send_keys is absent unless the Safety setting enables it", async () => {
  const server = createFakeServer();
  const result = registerProgressiveMcpTools(server, createDeps());
  assert.equal(result.initialToolCount, 15);
  assert.equal(server.handlers.has("terminal_send_keys"), false);

  // The loader can never reveal a setting-gated tool.
  await server.handlers.get(MCP_TOOL_LOADER_NAME)({ toolset: "all" });
  assert.equal(server.handlers.has("terminal_send_keys"), false);
});

test("terminal_send_keys is a core tool while enabled", () => {
  const server = createFakeServer();
  const result = registerProgressiveMcpTools(server, {
    ...createDeps(),
    isOptionalToolEnabled: (name) => name === "terminal_send_keys",
  });
  assert.equal(result.initialToolCount, 16);
  assert.equal(server.handlers.has("terminal_send_keys"), true);
});

test("refreshOptionalTools adds and removes terminal_send_keys as the setting changes", () => {
  let enabled = false;
  const server = createFakeServer();
  const result = registerProgressiveMcpTools(server, {
    ...createDeps(),
    isOptionalToolEnabled: () => enabled,
  });
  assert.equal(result.refreshOptionalTools(), false);

  enabled = true;
  assert.equal(result.refreshOptionalTools(), true);
  assert.equal(server.handlers.has("terminal_send_keys"), true);
  assert.equal(result.refreshOptionalTools(), false);

  enabled = false;
  assert.equal(result.refreshOptionalTools(), true);
  assert.equal(server.handlers.has("terminal_send_keys"), false);
});

test("connected MCP clients are told when terminal_send_keys appears and disappears", async () => {
  let enabled = false;
  const server = new McpServer({ name: "optional-test", version: "1.0.0" });
  const progressive = registerProgressiveMcpTools(server, {
    ...createDeps(),
    isOptionalToolEnabled: () => enabled,
  });
  const client = new Client({ name: "optional-test-client", version: "1.0.0" });
  let listChanged = 0;
  client.setNotificationHandler(ToolListChangedNotificationSchema, () => { listChanged += 1; });
  const [clientTransport, serverTransport] = InMemoryTransport.createLinkedPair();
  await server.connect(serverTransport);
  await client.connect(clientTransport);
  try {
    const names = async () => (await client.listTools()).tools.map(tool => tool.name);
    assert.equal((await names()).includes("terminal_send_keys"), false);

    enabled = true;
    progressive.refreshOptionalTools();
    assert.equal((await names()).includes("terminal_send_keys"), true);

    enabled = false;
    progressive.refreshOptionalTools();
    assert.equal((await names()).includes("terminal_send_keys"), false);
    assert.ok(listChanged >= 2);
  } finally {
    await client.close();
    await server.close();
  }
});

test("terminal_send_keys handler refuses when the setting is off and formats the screen when on", async () => {
  let enabled = false;
  const calls = [];
  const server = createFakeServer();
  registerProgressiveMcpTools(server, {
    ...createDeps(),
    rpcCall: async (method, params) => {
      calls.push({ method, params });
      return {
        ok: true,
        sessionId: "s-1",
        sent: 2,
        echo: "\"y\" Enter",
        wait: "matched",
        matched: "[Y/n]",
        screen: { ok: true, content: "Do you want to continue? [Y/n] y", alternateScreen: false },
      };
    },
    isSendKeysEnabled: () => enabled,
    isOptionalToolEnabled: () => true,
  });
  const handler = server.handlers.get("terminal_send_keys");
  assert.ok(handler, "terminal_send_keys is registered while enabled");

  const actions = [{ type: "type", text: "y" }, { type: "key", key: "Enter" }];
  const denied = await handler({ sessionId: "s-1", actions });
  assert.equal(denied.isError, true);
  assert.match(denied.content[0].text, /disabled/);
  assert.equal(calls.length, 0);

  enabled = true;
  const ok = await handler({ sessionId: "s-1", actions, waitFor: ["[Y/n]"] });
  assert.equal(ok.isError, undefined);
  assert.equal(calls[0].method, "netcatty/sendKeys");
  assert.deepEqual(calls[0].params.actions, actions);
  assert.deepEqual(calls[0].params.waitFor, ["[Y/n]"]);
  assert.match(ok.content[0].text, /^Sent: "y" Enter\nWait: matched "\[Y\/n\]"\nScreen:\n/);
  assert.match(ok.content[0].text, /\[Y\/n\] y/);
});
