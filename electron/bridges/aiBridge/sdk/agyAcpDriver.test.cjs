"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const { EventEmitter } = require("node:events");
const { PassThrough } = require("node:stream");

const {
  buildAgyAcpSpawnArgs,
  formatAgyAcpMcpServers,
  pickPermissionOptionId,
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

test("buildAgyAcpSpawnArgs only skips permissions for an explicit auto turn", () => {
  assert.deepEqual(buildAgyAcpSpawnArgs({ permissionMode: "confirm" }), ["acp", "--stdio"]);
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

test("formatAgyAcpMcpServers preserves buildInjectedMcpServers array and env pairs as well as keyed maps", () => {
  const fromArray = formatAgyAcpMcpServers([
    {
      name: "netcatty",
      type: "stdio",
      command: "node",
      args: ["server.js"],
      env: [
        { name: "NETCATTY_MCP_PORT", value: "9999" },
        { name: "NETCATTY_MCP_TOKEN", value: "secret" },
      ],
    },
  ]);
  assert.deepEqual(fromArray, [
    {
      name: "netcatty",
      command: "node",
      args: ["server.js"],
      env: [
        { name: "NETCATTY_MCP_PORT", value: "9999" },
        { name: "NETCATTY_MCP_TOKEN", value: "secret" },
      ],
    },
  ]);

  const fromMap = formatAgyAcpMcpServers({
    netcatty: { command: "node", args: ["server.js"], env: { PORT: "1234" } },
    remote: { type: "http", url: "https://example.test/mcp", headers: { Authorization: "Bearer x" } },
  });
  assert.deepEqual(fromMap, [
    { name: "netcatty", command: "node", args: ["server.js"], env: [{ name: "PORT", value: "1234" }] },
    { type: "http", name: "remote", url: "https://example.test/mcp", headers: [{ name: "Authorization", value: "Bearer x" }] },
  ]);
});

test("pickPermissionOptionId returns null in observer mode when only allow options exist", () => {
  const allowOnly = [
    { optionId: "opt-allow-1", kind: "allow_once" },
    { optionId: "opt-allow-2", kind: "allow_always" },
  ];
  assert.equal(pickPermissionOptionId(allowOnly, false), null);
  assert.equal(pickPermissionOptionId(allowOnly, true), "opt-allow-1");

  const withReject = [
    { optionId: "opt-allow-1", kind: "allow_once" },
    { optionId: "opt-reject-1", kind: "reject_once" },
  ];
  assert.equal(pickPermissionOptionId(withReject, false), "opt-reject-1");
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
        method: "session/update",
        params: {
          sessionId: "agy-sess-1",
          update: { sessionUpdate: "tool_call", toolCallId: "tc-1", title: "shell", rawInput: { cmd: "ls" } },
        },
      });
      send({
        jsonrpc: "2.0",
        method: "session/update",
        params: {
          sessionId: "agy-sess-1",
          update: {
            sessionUpdate: "tool_call_update", toolCallId: "tc-1", status: "completed",
            content: [{ type: "content", content: { type: "text", text: '{"summary":"ok"}' } }],
          },
        },
      });
      send({
        jsonrpc: "2.0", method: "session/update",
        params: { sessionId: "agy-sess-1", update: {
          sessionUpdate: "tool_call_update", toolCallId: "tc-fail", title: "read", status: "failed", rawOutput: "Permission denied",
        } },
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
      sessionId: (id) => events.push(["sessionId", id]),
      reasoning: (t) => events.push(["thought", t]),
      reasoningEnd: () => events.push(["thoughtEnd"]),
      text: (t) => events.push(["text", t]),
      toolCall: (name, args, id) => events.push(["toolCall", name, args, id]),
      toolResult: (id, output, name) => events.push(["toolResult", id, output, name]),
      emitDone: () => events.push(["done"]),
    },
  });

  assert.equal(result.sessionId, "agy-sess-1");
  assert.deepEqual(methods, ["initialize", "session/new", "session/set_model", "session/prompt"]);
  assert.deepEqual(events, [
    ["sessionId", "agy-sess-1"],
    ["thought", "thinking..."],
    ["thoughtEnd"],
    ["text", "Hello from AGY"],
    ["toolCall", "shell", { cmd: "ls" }, "tc-1"],
    ["toolResult", "tc-1", '{"summary":"ok"}', "shell"],
    ["toolCall", "read", {}, "tc-fail"],
    ["toolResult", "tc-fail", JSON.stringify({ ok: false, error: "Permission denied" }), "read"],
    ["done"],
  ]);
});

test("runAgyAcpTurn rechecks assertSessionValid after session/set_model before session/prompt", async () => {
  const methods = [];
  let checks = 0;
  const spawnImpl = () => createFakeAcpChild((msg, send) => {
    if (msg.method) methods.push(msg.method);
    if (msg.method === "initialize") {
      send({ jsonrpc: "2.0", id: msg.id, result: { protocolVersion: 1 } });
    } else if (msg.method === "session/new") {
      send({
        jsonrpc: "2.0",
        id: msg.id,
        result: { sessionId: "agy-sess-2", models: { currentModelId: "m1", availableModels: [] } },
      });
    } else if (msg.method === "session/set_model") {
      send({ jsonrpc: "2.0", id: msg.id, result: {} });
    } else if (msg.method === "session/prompt") {
      send({ jsonrpc: "2.0", id: msg.id, result: { stopReason: "end_turn" } });
    }
  });

  await assert.rejects(
    runAgyAcpTurn({
      prompt: "hello",
      cwd: process.cwd(),
      model: "m2",
      spawnImpl,
      assertSessionValid: () => {
        checks += 1;
        if (checks === 2) throw new Error("AI privacy policy changed");
      },
      emitter: { sessionId: () => {}, emitDone: () => assert.fail("should not emitDone") },
    }),
    /AI privacy policy changed/,
  );

  assert.equal(checks, 2);
  assert.deepEqual(methods, ["initialize", "session/new", "session/set_model"]);
});

test("runAgyAcpTurn replays historySeed when session/resume falls back to session/new", async () => {
  let receivedPrompt = "";
  const spawnImpl = () => createFakeAcpChild((msg, send) => {
    if (msg.method === "initialize") {
      send({
        jsonrpc: "2.0",
        id: msg.id,
        result: { protocolVersion: 1, agentCapabilities: { sessionCapabilities: { resume: {} } } },
      });
    } else if (msg.method === "session/resume") {
      send({ jsonrpc: "2.0", id: msg.id, error: { code: -32001, message: "session not found" } });
    } else if (msg.method === "session/new") {
      send({ jsonrpc: "2.0", id: msg.id, result: { sessionId: "agy-fresh-1" } });
    } else if (msg.method === "session/prompt") {
      receivedPrompt = msg.params.prompt.map((b) => b.text).join("");
      send({ jsonrpc: "2.0", id: msg.id, result: { stopReason: "end_turn" } });
    }
  });

  const res = await runAgyAcpTurn({
    prompt: "follow-up question",
    historySeed: "<conversation_history>previous turn</conversation_history>",
    resumeSessionId: "stale-sess-id",
    cwd: process.cwd(),
    spawnImpl,
    emitter: { sessionId: () => {}, emitDone: () => {} },
  });

  assert.equal(res.sessionId, "agy-fresh-1");
  assert.match(receivedPrompt, /previous turn/);
  assert.match(receivedPrompt, /follow-up question/);
});

test("runAgyAcpTurn keeps SIGKILL abort escalation active when child ignores SIGTERM", async () => {
  const signals = [];
  const ac = new AbortController();
  const spawnImpl = () => {
    const child = createFakeAcpChild((msg, send) => {
      if (msg.method === "initialize") {
        send({ jsonrpc: "2.0", id: msg.id, result: { protocolVersion: 1 } });
      } else if (msg.method === "session/new") {
        send({ jsonrpc: "2.0", id: msg.id, result: { sessionId: "agy-abort-1" } });
      } else if (msg.method === "session/prompt") {
        // Trigger abort while prompt is in flight
        setTimeout(() => ac.abort(), 10);
      }
    });
    child.kill = (sig) => {
      signals.push(sig);
      if (sig === "SIGKILL" && child.exitCode === null) {
        child.exitCode = 137;
        child.signalCode = "SIGKILL";
        child.emit("close", 137);
      }
      return true;
    };
    return child;
  };

  await assert.rejects(
    runAgyAcpTurn({
      prompt: "hang",
      cwd: process.cwd(),
      signal: ac.signal,
      abortGraceMs: 40,
      spawnImpl,
      emitter: { sessionId: () => {}, emitDone: () => assert.fail("should not emitDone on abort") },
    }),
    /Turn aborted/,
  );

  assert.ok(signals.includes("SIGTERM"), `expected SIGTERM in ${JSON.stringify(signals)}`);
  assert.ok(signals.includes("SIGKILL"), `expected SIGKILL in ${JSON.stringify(signals)}`);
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

test("model discovery falls back immediately when the ACP process cannot start or exits", async () => {
  for (const failure of ["error", "close"]) {
    const spawnImpl = (_bin, args) => {
      const child = createFakeAcpChild(() => {});
      setImmediate(() => {
        if (args[0] === "models") {
          child.stdout.write("model-1\tModel One\n");
          child.exitCode = 0;
          child.emit("close", 0);
        } else if (failure === "error") {
          child.emit("error", new Error("spawn failed"));
        } else {
          child.emit("close", 1);
        }
      });
      return child;
    };
    const catalog = await listAgyAcpModels({ spawnImpl });
    assert.deepEqual(catalog.models, [{ id: "model-1", name: "Model One" }]);
  }
});

test("Confirm requires a fresh renderer decision and Observer denies native permission requests", async () => {
  for (const [permissionMode, decision, expected] of [
    ["confirm", true, "yes"], ["confirm", false, "no"], ["observer", true, "no"],
  ]) {
    let requestCount = 0;
    let promptId;
    let permission;
    await runAgyAcpTurn({
      prompt: "verify confirmation",
      permissionMode,
      chatSessionId: "chat-1",
      requestApprovalFromRenderer: async (_name, args, chat, options) => {
        requestCount++;
        assert.deepEqual(args, { title: "test operation" });
        assert.equal(chat, "chat-1");
        assert.equal(options.requireFreshApproval, true);
        return decision;
      },
      spawnImpl: () => createFakeAcpChild((msg, send) => {
        if (msg.method === "initialize") send({ id: msg.id, result: {} });
        if (msg.method === "session/new") send({ id: msg.id, result: { sessionId: "s" } });
        if (msg.method === "session/prompt") {
          promptId = msg.id;
          send({ id: 42, method: "session/request_permission", params: {
            sessionId: "s", toolCall: { title: "test operation" },
            options: [{ optionId: "yes", kind: "allow_once" }, { optionId: "no", kind: "reject_once" }],
          } });
        }
        if (msg.id === 42 && !msg.method) {
          permission = msg.result?.outcome;
          send({ id: promptId, result: { stopReason: "end_turn" } });
        }
      }),
    });
    assert.equal(requestCount, permissionMode === "confirm" ? 1 : 0);
    assert.deepEqual(permission, { outcome: "selected", optionId: expected });
  }
});

test("model discovery waits for a stubborn probe to terminate", async () => {
  const signals = [];
  const spawnImpl = (_bin, _args, options) => {
    assert.equal(options.detached, process.platform !== "win32");
    const child = createFakeAcpChild((msg, send) => {
      if (msg.method === "initialize") send({ id: msg.id, result: {} });
      if (msg.method === "session/new") send({ id: msg.id, result: {
        sessionId: "probe", models: { availableModels: [{ modelId: "test" }] },
      } });
    });
    child.kill = (signal) => {
      signals.push(signal);
      if (signal === "SIGKILL") {
        child.signalCode = signal;
        setImmediate(() => child.emit("close", null));
      }
    };
    return child;
  };
  const { models } = await listAgyAcpModels({ spawnImpl });
  assert.equal(models[0].id, "test");
  assert.ok(signals.includes("SIGKILL"));
});
