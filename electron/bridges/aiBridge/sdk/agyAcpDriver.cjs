"use strict";

/**
 * Antigravity CLI (`agy`) ACP turn runner — `agy acp --stdio` JSON-RPC client.
 *
 * Lifecycle (Agent Client Protocol):
 *   initialize
 *   -> session/resume | session/load | session/new (with injected mcpServers)
 *   -> session/set_model (when an explicit model is requested)
 *   -> session/prompt (with text + image blocks)
 *   session/update notifications -> canonical Netcatty emitter events
 *
 * Keeps acceptUpdates=false until session/prompt so any session/load history
 * replay never pollutes the current assistant bubble.
 */
const { spawn } = require("node:child_process");
const path = require("node:path");
const {
  closeReasoning,
  createBoundedTextCollector,
  resultToText: sharedResultToText,
  signalProcessTree,
} = require("./sdkDriverUtils.cjs");

const AGY_ACP_PROTOCOL_VERSION = 1;
const AGY_ACP_ABORT_GRACE_MS = 1_500;
const AGY_ACP_MODEL_LIST_TIMEOUT_MS = 8_000;
const MAX_AGY_ACP_LINE_BYTES = 10 * 1024 * 1024;
const MAX_AGY_ACP_STDERR_CHARS = 64 * 1024;

function resolveAgyAcpCwd(cwd) {
  const raw = String(cwd || process.cwd() || ".").trim() || ".";
  try {
    return path.resolve(raw);
  } catch {
    return raw;
  }
}

/**
 * Build argv for `agy acp --stdio`.
 */
function buildAgyAcpSpawnArgs({ permissionMode } = {}) {
  const args = ["acp", "--stdio"];
  const mode = String(permissionMode || "confirm").toLowerCase();
  if (mode === "auto") {
    args.push("--dangerously-skip-permissions");
  }
  return args;
}

function toAcpNameValuePairs(input) {
  if (Array.isArray(input)) {
    const pairs = [];
    for (const entry of input) {
      if (!entry || typeof entry !== "object") continue;
      const name = typeof entry.name === "string" ? entry.name.trim() : "";
      if (!name) continue;
      pairs.push({ name, value: String(entry.value ?? "") });
    }
    return pairs;
  }
  if (input && typeof input === "object") {
    return Object.entries(input).map(([k, v]) => ({ name: k, value: String(v ?? "") }));
  }
  return [];
}

/**
 * Convert Netcatty's injected MCP server configs into ACP `mcpServers` entries.
 * Supports both the canonical array shape returned by `buildInjectedMcpServers()`
 * (`[{ name, type: 'stdio', command, args, env: [{ name, value }] }]`) and
 * keyed `{ [name]: cfg }` maps.
 */
function formatAgyAcpMcpServers(injectedMcpServers) {
  if (!injectedMcpServers || typeof injectedMcpServers !== "object") return [];
  const entries = Array.isArray(injectedMcpServers)
    ? injectedMcpServers
      .filter((cfg) => cfg && typeof cfg === "object")
      .map((cfg) => [String(cfg.name || "").trim(), cfg])
    : Object.entries(injectedMcpServers);
  const servers = [];
  for (const [rawName, cfg] of entries) {
    if (!cfg || typeof cfg !== "object") continue;
    const name = String(cfg.name || rawName || "").trim();
    if (!name) continue;
    if (cfg.url && (cfg.type === "http" || cfg.type === "sse" || !cfg.command)) {
      servers.push({
        type: cfg.type === "sse" ? "sse" : "http",
        name,
        url: String(cfg.url),
        headers: toAcpNameValuePairs(cfg.headers),
      });
    } else if (cfg.command) {
      servers.push({
        name,
        command: String(cfg.command),
        args: Array.isArray(cfg.args) ? cfg.args.map(String) : [],
        env: toAcpNameValuePairs(cfg.env),
      });
    }
  }
  return servers;
}

/**
 * Parse `agy models` stdout lines (`<modelId>\t<Display Name>`).
 */
function parseAgyModelsCliOutput(stdout) {
  const models = [];
  const seen = new Set();
  for (const rawLine of String(stdout || "").split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || /^fetching\b/i.test(line)) continue;
    const parts = line.split(/\t+/);
    const id = String(parts[0] || "").trim();
    if (!id || /\s/.test(id) || seen.has(id)) continue;
    seen.add(id);
    const name = String(parts[1] || id).trim() || id;
    models.push({ id, name });
  }
  return models;
}

/**
 * Extract model catalog from ACP `session/new` result.
 */
function extractAgyAcpModels(sessionResult) {
  const modelsObj = sessionResult?.models;
  const available = Array.isArray(modelsObj?.availableModels)
    ? modelsObj.availableModels
    : [];
  const models = [];
  const seen = new Set();
  for (const entry of available) {
    const id = String(entry?.modelId || entry?.id || "").trim();
    if (!id || seen.has(id)) continue;
    seen.add(id);
    const name = String(entry?.name || id).trim() || id;
    models.push({ id, name });
  }
  const currentModelId = String(modelsObj?.currentModelId || "").trim() || undefined;
  return { models, currentModelId };
}

function createLineBuffer(onLine, maxBytes = MAX_AGY_ACP_LINE_BYTES) {
  let chunks = [];
  let bufferedBytes = 0;
  let droppingOversized = false;

  return {
    push(chunk) {
      const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk), "utf8");
      let start = 0;
      for (let i = 0; i < buf.length; i += 1) {
        if (buf[i] === 0x0a) {
          const piece = buf.subarray(start, i);
          if (!droppingOversized) {
            if (bufferedBytes + piece.length <= maxBytes) {
              chunks.push(piece);
              const line = Buffer.concat(chunks).toString("utf8").replace(/\r$/, "");
              chunks = [];
              bufferedBytes = 0;
              if (line.trim()) onLine(line);
            } else {
              chunks = [];
              bufferedBytes = 0;
            }
          } else {
            droppingOversized = false;
            chunks = [];
            bufferedBytes = 0;
          }
          start = i + 1;
        }
      }
      if (start < buf.length) {
        const rem = buf.subarray(start);
        if (!droppingOversized) {
          if (bufferedBytes + rem.length > maxBytes) {
            droppingOversized = true;
            chunks = [];
            bufferedBytes = 0;
          } else {
            chunks.push(rem);
            bufferedBytes += rem.length;
          }
        }
      }
    },
    flush() {
      if (!droppingOversized && chunks.length > 0) {
        const line = Buffer.concat(chunks).toString("utf8").replace(/\r$/, "");
        if (line.trim()) onLine(line);
      }
      chunks = [];
      bufferedBytes = 0;
      droppingOversized = false;
    },
  };
}

function spawnAgyProcess(binPath, args, { cwd, env, spawnImpl = spawn } = {}) {
  const command = String(binPath || "agy").trim() || "agy";
  const needsShell = process.platform === "win32" && /\.(cmd|bat)$/i.test(command);
  return spawnImpl(command, args, {
    cwd,
    env: env || process.env,
    stdio: ["pipe", "pipe", "pipe"],
    detached: process.platform !== "win32",
    windowsHide: true,
    shell: needsShell,
  });
}

// Own the ACP process and its native children until teardown completes. A
// POSIX group may outlive its leader if a tool ignores the first signal.
function trackAgyProcess(child) {
  let exited = false;
  const exit = new Promise((resolve) => {
    const finish = () => { exited = true; resolve(); };
    child.once("error", finish);
    child.once("close", finish);
  });
  const waitForExit = async (timeoutMs) => {
    let timer;
    try {
      await Promise.race([exit, new Promise((resolve) => { timer = setTimeout(resolve, timeoutMs); })]);
    } finally {
      clearTimeout(timer);
    }
  };
  const groupAlive = () => {
    if (process.platform === "win32" || !child.pid) return false;
    try { process.kill(-child.pid, 0); return true; } catch { return false; }
  };
  return {
    exit,
    async stop(graceMs = 500) {
      child.stdin?.end();
      if (!exited) {
        signalProcessTree(child, process.platform === "win32" ? "SIGKILL" : "SIGTERM");
        await waitForExit(graceMs);
      }
      if (!exited || groupAlive()) {
        signalProcessTree(child, "SIGKILL");
        if (!exited) await waitForExit(500);
      }
    },
  };
}

function buildAgyPromptBlocks(prompt, attachments) {
  const blocks = [];
  const text = String(prompt || "");
  if (text) {
    blocks.push({ type: "text", text });
  }
  if (Array.isArray(attachments)) {
    for (const att of attachments) {
      if (!att || typeof att !== "object") continue;
      if (
        typeof att.base64Data === "string"
        && att.base64Data
        && typeof att.mediaType === "string"
        && att.mediaType.startsWith("image/")
      ) {
        blocks.push({
          type: "image",
          data: att.base64Data,
          mimeType: att.mediaType,
        });
      }
    }
  }
  if (blocks.length === 0) {
    blocks.push({ type: "text", text: "" });
  }
  return blocks;
}

function pickPermissionOptionId(options, approved) {
  if (!Array.isArray(options)) return null;
  // Renderer approval authorizes this request only.
  const kinds = approved ? ["allow_once"] : ["reject_once", "reject_always"];
  for (const kind of kinds) {
    const option = options.find((entry) => entry?.kind === kind && entry.optionId);
    if (option) return option.optionId;
  }
  return null;
}

function extractTextFromContent(content) {
  if (!content) return "";
  if (typeof content === "string") return content;
  if (typeof content.text === "string") return content.text;
  if (Array.isArray(content)) {
    return content
      .map((item) => (typeof item === "string" ? item : (typeof item?.text === "string" ? item.text : "")))
      .join("");
  }
  return "";
}

function getAgyToolOutput(update) {
  if (update.rawOutput != null) return sharedResultToText(update.rawOutput);
  if (!Array.isArray(update.content)) return sharedResultToText(update.content ?? update.error ?? "");
  return update.content.map((block) => {
    const payload = block?.type === "content" ? block.content : block;
    return payload?.type === "text" ? String(payload.text ?? "") : sharedResultToText(payload);
  }).join("\n");
}

/**
 * Create a lightweight JSON-RPC 2.0 client over an ACP child process's stdio.
 */
function createAcpRpcClient(child, { onNotification, onRequest } = {}) {
  let nextId = 1;
  const pending = new Map();
  let closed = false;

  const rejectAll = (err) => {
    closed = true;
    for (const { reject } of pending.values()) {
      reject(err);
    }
    pending.clear();
  };

  const writeMessage = (payload) => {
    if (closed || !child.stdin || child.stdin.destroyed || !child.stdin.writable) return false;
    try {
      child.stdin.write(`${JSON.stringify(payload)}\n`);
      return true;
    } catch {
      return false;
    }
  };

  const handleLine = (line) => {
    let msg;
    try {
      msg = JSON.parse(line);
    } catch {
      return;
    }
    if (!msg || typeof msg !== "object") return;

    // Response to one of our outgoing requests
    if (msg.id !== undefined && msg.method === undefined) {
      const entry = pending.get(msg.id);
      if (!entry) return;
      pending.delete(msg.id);
      if (msg.error) {
        const errMsg = msg.error?.message || JSON.stringify(msg.error);
        const err = new Error(`ACP ${entry.method} error: ${errMsg}`);
        err.code = msg.error?.code;
        entry.reject(err);
      } else {
        entry.resolve(msg.result);
      }
      return;
    }

    // Server-initiated request (expects a JSON-RPC response)
    if (msg.id !== undefined && typeof msg.method === "string") {
      Promise.resolve()
        .then(() => (onRequest ? onRequest(msg.method, msg.params) : null))
        .then((result) => {
          writeMessage({ jsonrpc: "2.0", id: msg.id, result: result ?? {} });
        })
        .catch((err) => {
          writeMessage({
            jsonrpc: "2.0",
            id: msg.id,
            error: { code: -32000, message: err instanceof Error ? err.message : String(err) },
          });
        });
      return;
    }

    // Notification
    if (typeof msg.method === "string" && onNotification) {
      try {
        onNotification(msg.method, msg.params);
      } catch {
        // Ignore handler errors on individual notifications.
      }
    }
  };

  child.stdin?.on("error", rejectAll);
  const lineBuffer = createLineBuffer(handleLine);
  child.stdout?.on("data", (chunk) => lineBuffer.push(chunk));
  child.stdout?.on("end", () => lineBuffer.flush());

  return {
    request(method, params, { timeoutMs } = {}) {
      if (closed) return Promise.reject(new Error(`ACP client closed before ${method}`));
      const id = nextId;
      nextId += 1;
      return new Promise((resolve, reject) => {
        let timer = null;
        const wrapResolve = (val) => {
          if (timer) clearTimeout(timer);
          resolve(val);
        };
        const wrapReject = (err) => {
          if (timer) clearTimeout(timer);
          reject(err);
        };
        if (timeoutMs && timeoutMs > 0) {
          timer = setTimeout(() => {
            pending.delete(id);
            reject(new Error(`ACP ${method} timed out after ${timeoutMs}ms`));
          }, timeoutMs);
        }
        pending.set(id, { method, resolve: wrapResolve, reject: wrapReject });
        if (!writeMessage({ jsonrpc: "2.0", id, method, params: params ?? {} })) {
          pending.delete(id);
          wrapReject(new Error(`Failed to write ACP ${method} request`));
        }
      });
    },
    notify(method, params) {
      return writeMessage({ jsonrpc: "2.0", method, params: params ?? {} });
    },
    rejectAll,
  };
}

/**
 * Run one turn against `agy acp --stdio`.
 */
async function runAgyAcpTurn({
  prompt,
  historySeed,
  attachments,
  cwd,
  model,
  env,
  binPath,
  permissionMode = "confirm",
  chatSessionId,
  requestApprovalFromRenderer,
  clearPendingApprovals,
  resumeSessionId,
  injectedMcpServers,
  emitter,
  signal,
  assertSessionValid,
  spawnImpl = spawn,
  abortGraceMs = AGY_ACP_ABORT_GRACE_MS,
} = {}) {
  const resolvedCwd = resolveAgyAcpCwd(cwd);
  const args = buildAgyAcpSpawnArgs({ permissionMode });
  const child = spawnAgyProcess(binPath, args, { cwd: resolvedCwd, env, spawnImpl });

  const processGuard = trackAgyProcess(child);
  const stderrCollector = createBoundedTextCollector(MAX_AGY_ACP_STDERR_CHARS);
  child.stderr?.on("data", (chunk) => stderrCollector.push(chunk));

  let acceptUpdates = false;
  let activeSessionId = null;
  const reasoningState = { reasoningOpen: false };
  const startedTools = new Map();
  let pendingApprovals = 0;

  const emitCloseReasoning = () => closeReasoning(reasoningState, emitter);

  const handleSessionUpdate = (params) => {
    if (!acceptUpdates || params?.sessionId !== activeSessionId) return;
    const update = params.update;
    if (!update || typeof update !== "object") return;
    const kind = update.sessionUpdate;

    if (kind === "agent_thought_chunk") {
      const text = extractTextFromContent(update.content);
      if (text) {
        reasoningState.reasoningOpen = true;
        emitter?.reasoning?.(text);
      }
      return;
    }

    if (kind === "agent_message_chunk") {
      const text = extractTextFromContent(update.content);
      if (text) {
        emitCloseReasoning();
        emitter?.text?.(text);
      }
      return;
    }

    if (kind === "tool_call") {
      emitCloseReasoning();
      const toolCallId = String(update.toolCallId || update.id || "");
      const toolName = String(update.title || update.name || update.kind || "tool");
      if (toolCallId && !startedTools.has(toolCallId)) {
        startedTools.set(toolCallId, toolName);
        emitter?.toolCall?.(toolName, update.rawInput ?? {}, toolCallId);
      }
      return;
    }

    if (kind === "tool_call_update") {
      const toolCallId = String(update.toolCallId || update.id || "");
      const toolName = startedTools.get(toolCallId) || update.title || update.name;
      const status = String(update.status || "").toLowerCase();
      if (toolCallId && !startedTools.has(toolCallId) && (update.title || update.name)) {
        emitCloseReasoning();
        startedTools.set(toolCallId, toolName);
        emitter?.toolCall?.(toolName, update.rawInput ?? {}, toolCallId);
      }
      if (toolCallId && (status === "completed" || status === "failed" || status === "cancelled")) {
        const resultText = getAgyToolOutput(update);
        const output = status === "completed" ? resultText
          : JSON.stringify({ ok: false, error: resultText || `Tool call ${status}` });
        emitter?.toolResult?.(toolCallId, output, toolName);
      }
    }
  };

  const rpc = createAcpRpcClient(child, {
    onNotification(method, params) {
      if (method === "session/update") {
        handleSessionUpdate(params);
      }
    },
    async onRequest(method, params) {
      if (method === "session/request_permission") {
        if (!acceptUpdates || params?.sessionId !== activeSessionId || signal?.aborted) {
          return { outcome: { outcome: "cancelled" } };
        }
        let approved = permissionMode === "auto";
        if (permissionMode === "confirm" && chatSessionId && requestApprovalFromRenderer
          && pickPermissionOptionId(params.options, true)) {
          pendingApprovals += 1;
          try {
            approved = await requestApprovalFromRenderer(
              "Antigravity CLI permission", params.toolCall || {}, chatSessionId, { requireFreshApproval: true },
            );
          } finally {
            pendingApprovals -= 1;
          }
        }
        assertSessionValid?.(activeSessionId);
        const optionId = pickPermissionOptionId(params.options, approved === true && acceptUpdates && !signal?.aborted);
        if (optionId) {
          return { outcome: { outcome: "selected", optionId } };
        }
        return { outcome: { outcome: "cancelled" } };
      }
      return {};
    },
  });

  child.once("error", rpc.rejectAll);
  child.once("close", (code) => {
    const detail = stderrCollector.text().trim().slice(-500);
    rpc.rejectAll(new Error(`Antigravity ACP exited with code ${code}${detail ? `: ${detail}` : ""}`));
  });
  const onAbort = () => {
    if (activeSessionId) rpc.notify("session/cancel", { sessionId: activeSessionId });
    rpc.rejectAll(new Error("Turn aborted"));
  };
  if (signal?.aborted) onAbort();
  else signal?.addEventListener("abort", onAbort, { once: true });

  let turnSucceeded = false;

  try {
    const initResult = await rpc.request("initialize", {
      protocolVersion: AGY_ACP_PROTOCOL_VERSION,
      clientInfo: { name: "netcatty", version: "1.0.0" },
      clientCapabilities: {},
    });

    const caps = initResult?.agentCapabilities || {};
    const sessionCaps = caps.sessionCapabilities || caps.session_capabilities || {};
    const mcpServers = formatAgyAcpMcpServers(injectedMcpServers);

    let sessionResult = null;
    let resumedNativeSession = false;
    if (resumeSessionId) {
      const resumeMethod = sessionCaps.resume ? "session/resume" : (caps.loadSession || caps.load_session ? "session/load" : null);
      if (resumeMethod) {
        try {
          sessionResult = await rpc.request(resumeMethod, {
            sessionId: resumeSessionId,
            cwd: resolvedCwd,
            mcpServers,
          });
          activeSessionId = sessionResult?.sessionId || resumeSessionId;
          resumedNativeSession = true;
        } catch {
          // Fall through to creating a fresh ACP session.
          sessionResult = null;
        }
      }
    }

    if (!sessionResult) {
      sessionResult = await rpc.request("session/new", {
        cwd: resolvedCwd,
        mcpServers,
      });
      activeSessionId = sessionResult?.sessionId || null;
    }

    if (!activeSessionId) {
      throw new Error("Antigravity ACP did not return a sessionId");
    }

    if (typeof assertSessionValid === "function") {
      assertSessionValid(activeSessionId);
    }
    emitter?.sessionId?.(activeSessionId);

    const requestedModel = String(model || "").trim();
    const currentModelId = String(sessionResult?.models?.currentModelId || "").trim();
    if (requestedModel && requestedModel !== currentModelId) {
      try {
        await rpc.request("session/set_model", {
          sessionId: activeSessionId,
          modelId: requestedModel,
        });
      } catch {
        // Keep session's default model if set_model is rejected or unsupported.
      }
    }

    // Recheck privacy/abort guard immediately before sending the prompt,
    // because session/set_model introduces an async wait.
    if (typeof assertSessionValid === "function") {
      assertSessionValid(activeSessionId);
    }

    const effectivePrompt = resumeSessionId && !resumedNativeSession && typeof historySeed === "string" && historySeed.trim()
      ? `${historySeed.trim()}\n\n${String(prompt || "")}`
      : prompt;

    acceptUpdates = true;
    const promptResult = await rpc.request("session/prompt", {
      sessionId: activeSessionId,
      prompt: buildAgyPromptBlocks(effectivePrompt, attachments),
    });

    emitCloseReasoning();
    if (promptResult?.usage && typeof emitter?.usage === "function") {
      const u = promptResult.usage;
      const inputTokens = Number(u.inputTokens ?? u.input_tokens ?? 0);
      const outputTokens = Number(u.outputTokens ?? u.output_tokens ?? 0);
      if (inputTokens > 0 || outputTokens > 0) {
        emitter.usage({ inputTokens, outputTokens });
      }
    }

    turnSucceeded = true;
    return { sessionId: activeSessionId };
  } finally {
    acceptUpdates = false;
    if (pendingApprovals && chatSessionId) clearPendingApprovals?.(chatSessionId);
    signal?.removeEventListener("abort", onAbort);
    await processGuard.stop(signal?.aborted ? abortGraceMs : 500);
    if (turnSucceeded && !signal?.aborted) {
      emitter?.emitDone?.();
    }
  }
}

/**
 * List available models via `agy models` CLI output (fallback when ACP probe fails).
 */
async function listAgyCliModels({ binPath, env, cwd, signal, spawnImpl = spawn } = {}) {
  if (signal?.aborted) return { models: [] };
  const resolvedCwd = resolveAgyAcpCwd(cwd);
  let child;
  try {
    child = spawnAgyProcess(binPath, ["models"], { cwd: resolvedCwd, env, spawnImpl });
  } catch {
    return { models: [] };
  }

  const processGuard = trackAgyProcess(child);
  const stdout = createBoundedTextCollector(256 * 1024);
  child.stdout?.on("data", (chunk) => stdout.push(chunk));
  child.stderr?.resume();
  const deadline = AbortSignal.timeout(AGY_ACP_MODEL_LIST_TIMEOUT_MS);
  const stop = signal ? AbortSignal.any([signal, deadline]) : deadline;
  let onAbort;
  try {
    const aborted = new Promise((resolve) => {
      onAbort = resolve;
      if (stop.aborted) resolve();
      else stop.addEventListener("abort", resolve, { once: true });
    });
    await Promise.race([processGuard.exit, aborted]);
    const models = stop.aborted || child.exitCode !== 0 ? [] : parseAgyModelsCliOutput(stdout.text());
    return { models, currentModelId: models[0]?.id };
  } finally {
    stop.removeEventListener("abort", onAbort);
    await processGuard.stop();
  }
}

/**
 * List available models via ACP `initialize` + `session/new`, falling back to `agy models`.
 */
async function listAgyAcpModels({ binPath, env, cwd, signal, spawnImpl = spawn } = {}) {
  if (signal?.aborted) return { models: [] };
  const resolvedCwd = resolveAgyAcpCwd(cwd);
  let child;
  try {
    child = spawnAgyProcess(binPath, ["acp", "--stdio"], { cwd: resolvedCwd, env, spawnImpl });
  } catch {
    return listAgyCliModels({ binPath, env, cwd: resolvedCwd, signal, spawnImpl });
  }

  const processGuard = trackAgyProcess(child);
  // The probe only uses stdout for RPC. Drain stderr even when startup is noisy.
  child.stderr?.resume();
  const rpc = createAcpRpcClient(child);
  child.once("error", rpc.rejectAll);
  child.once("close", () => rpc.rejectAll(new Error("Antigravity ACP model probe exited")));
  const onAbort = () => rpc.rejectAll(new Error("Model list aborted"));
  if (signal?.aborted) onAbort();
  else signal?.addEventListener("abort", onAbort, { once: true });

  try {
    await rpc.request("initialize", {
      protocolVersion: AGY_ACP_PROTOCOL_VERSION,
      clientInfo: { name: "netcatty", version: "1.0.0" },
      clientCapabilities: {},
    }, { timeoutMs: AGY_ACP_MODEL_LIST_TIMEOUT_MS });
    const sessionResult = await rpc.request("session/new", {
      cwd: resolvedCwd,
      mcpServers: [],
    }, { timeoutMs: AGY_ACP_MODEL_LIST_TIMEOUT_MS });
    const extracted = extractAgyAcpModels(sessionResult);
    if (extracted.models.length > 0) {
      return extracted;
    }
  } catch {
    // Fall back to `agy models` CLI.
  } finally {
    signal?.removeEventListener("abort", onAbort);
    await processGuard.stop();
  }

  if (signal?.aborted) return { models: [] };
  return listAgyCliModels({ binPath, env, cwd: resolvedCwd, signal, spawnImpl });
}

module.exports = {
  AGY_ACP_PROTOCOL_VERSION,
  buildAgyAcpSpawnArgs,
  formatAgyAcpMcpServers,
  pickPermissionOptionId,
  parseAgyModelsCliOutput,
  extractAgyAcpModels,
  runAgyAcpTurn,
  listAgyAcpModels,
  listAgyCliModels,
};
