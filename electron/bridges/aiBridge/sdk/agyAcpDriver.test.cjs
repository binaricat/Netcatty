"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const { EventEmitter } = require("node:events");
const { PassThrough } = require("node:stream");

const {
  buildAgyAcpSpawnArgs,
  formatAgyAcpMcpServers,
  parseAgyModelsCliOutput,
  extractAgyAcpModels,
  runAgyAcpTurn,
  listAgyAcpModels,
} = require("./agyAcpDriver.cjs");

function createFakeAcpChild(onMessage) {
  const child = new EventEmitter();
  child.stdin = new PassThrough();
  child.stdout = new PassThrough();
  child.stderr = new PassThrough();
  child.exitCode = null;
  child.signalCode = null;
  child.kill = () => {
    if (child.exitCode === null) {
      child.exitCode = 0;
      child.emit("close", 0);
    }
    return true;
  };
  let buf = "";
  child.stdin.on("data", (chunk) => {
    buf += chunk.toString("utf8");
    const lines = buf.split("\n");
    buf = lines.pop() || "";
    for (const line of lines) {
      if (!line.trim()) continue;
      onMessage(JSON.parse(line), (resp) => {
        child.stdout.write(`${JSON.stringify(resp)}\n`);
      });
    }
  });
  return child;
}

test("buildAgyAcpSpawnArgs enables --dangerously-skip-permissions unless observer mode", () => {
  assert.deepEqual(buildAgyAcpSpawnArgs({ permissionMode: "confirm" }), ["acp", "--stdio", "--dangerously-skip-permissions"]);
  assert.deepEqual(buildAgyAcpSpawnArgs({ permissionMode: "auto" }), ["acp", "--stdio", "--dangerously-skip-permissions"]);
  assert.deepEqual(buildAgyAcpSpawnArgs({ permissionMode: "observer" }), ["acp", "--stdio"]);
});

test("parseAgyModelsCliOutput parses tab-separated agy models lines and skips status header", () => {
  const models = parseAgyModelsCliOutput([
    "Fetching available models...",
    "gemini-4-neon-high\tGemini 4 Neon (High)",
    "claude-sonnet-5-5-medium\tClaude Sonnet 5.5 (Medium)",
    "gemini-4-neon-high\tDuplicate Should Be Ignored",
  ].join("\n"));

  assert.deepEqual(models, [
    { id: "gemini-4-neon-high", name: "Gemini 4 Neon (High)" },
    { id: "claude-sonnet-5-5-medium", name: "Claude Sonnet 5.5 (Medium)" },
  ]);
});

test("formatAgyAcpMcpServers converts stdio and http MCP server configs", () => {
  const formatted = formatAgyAcpMcpServers({
    netcatty: { command: "node", args: ["server.js"], env: { PORT: "1234" } },
    remote: { type: "http", url: "https://example.test/mcp", headers: { Authorization: "Bearer x" } },
  });
  assert.deepEqual(formatted, [
    { name: "netcatty", command: "node", args: ["server.js"], env: [{ name: "PORT", value: "1234" }] },
    { type: "http", name: "remote", url: "https://example.test/mcp", headers: [{ name: "Authorization", value: "Bearer x" }] },
  ]);
});

test("extractAgyAcpModels extracts availableModels and currentModelId from session/new", () => {
  const out = extractAgyAcpModels({
    sessionId: "s-1",
    models: {
      currentModelId: "gemini-4-neon-high",
      availableModels: [
        { modelId: "gemini-4-neon-high", name: "Gemini 4 Neon (High)" },
        { modelId: "claude-opus-5-5-high", name: "Claude Opus 5.5 (High)" },
      ],
    },
  });
  assert.equal(out.currentModelId, "gemini-4-neon-high");
  assert.equal(out.models.length, 2);
});

test("runAgyAcpTurn completes initialize, session/new, session/set_model, streaming updates, and permission approval", async () => {
  const events = [];
  const methods = [];
  const spawnImpl = () => createFakeAcpChild((msg, send) => {
    if (msg.method) methods.push(msg.method);
    if (msg.method === "initialize") {
      send({
        jsonrpc: "2.0",
        id: msg.id,
        result: {
          protocolVersion: 1,
          agentCapabilities: { loadSession: true, sessionCapabilities: { resume: {} } },
        },
      });
    } else if (msg.method === "session/new") {
      send({
        jsonrpc: "2.0",
        id: msg.id,
        result: {
          sessionId: "agy-sess-1",
          models: { currentModelId: "gemini-4-neon-high", availableModels: [] },
        },
      });
    } else if (msg.method === "session/set_model") {
      send({ jsonrpc: "2.0", id: msg.id, result: {} });
    } else if (msg.method === "session/prompt") {
      send({
        jsonrpc: "2.0",
        method: "session/update",
        params: {
          sessionId: "agy-sess-1",
          update: { sessionUpdate: "agent_thought_chunk", content: { type: "text", text: "thinking..." } },
        },
      });
      send({
        jsonrpc: "2.0",
        method: "session/update",
        params: {
          sessionId: "agy-sess-1",
          update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "Hello from AGY" } },
        },
      });
      send({
        jsonrpc: "2.0",
        id: msg.id,
        result: { stopReason: "end_turn" },
      });
    }
  });

  const result = await runAgyAcpTurn({
    prompt: "say hi",
    cwd: process.cwd(),
    model: "claude-sonnet-5-5-high",
    permissionMode: "auto",
    spawnImpl,
    emitter: {
      session: (id) => events.push(["session", id]),
      reasoningDelta: (t) => events.push(["thought", t]),
      reasoningEnd: () => events.push(["thoughtEnd"]),
      textDelta: (t) => events.push(["text", t]),
    },
  });

  assert.equal(result.sessionId, "agy-sess-1");
  assert.deepEqual(methods, ["initialize", "session/new", "session/set_model", "session/prompt"]);
  assert.deepEqual(events, [
    ["session", "agy-sess-1"],
    ["thought", "thinking..."],
    ["thoughtEnd"],
    ["text", "Hello from AGY"],
  ]);
});

test("listAgyAcpModels returns catalog from ACP session/new", async () => {
  const spawnImpl = () => createFakeAcpChild((msg, send) => {
    if (msg.method === "initialize") {
      send({ jsonrpc: "2.0", id: msg.id, result: { protocolVersion: 1 } });
    } else if (msg.method === "session/new") {
      send({
        jsonrpc: "2.0",
        id: msg.id,
        result: {
          sessionId: "probe-1",
          models: {
            currentModelId: "gemini-4-neon-high",
            availableModels: [
              { modelId: "gemini-4-neon-high", name: "Gemini 4 Neon (High)" },
            ],
          },
        },
      });
    }
  });

  const catalog = await listAgyAcpModels({ binPath: "agy", cwd: process.cwd(), spawnImpl });
  assert.equal(catalog.currentModelId, "gemini-4-neon-high");
  assert.deepEqual(catalog.models, [{ id: "gemini-4-neon-high", name: "Gemini 4 Neon (High)" }]);
});
