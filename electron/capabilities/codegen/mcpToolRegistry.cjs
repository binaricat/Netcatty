"use strict";

const { z } = require("zod");
const { listMcpTools } = require("./toolSurfaces.cjs");

const TERMINAL_EXECUTE_TOOLS = new Set(["terminal_execute"]);
const TERMINAL_START_TOOLS = new Set(["terminal_start"]);
const TERMINAL_POLL_TOOLS = new Set(["terminal_poll"]);
const TERMINAL_STOP_TOOLS = new Set(["terminal_stop"]);
const SESSION_CLOSE_TOOLS = new Set(["session_close"]);
const CONTEXT_TOOLS = new Set(["get_environment"]);
const ATTACHMENT_LIST_TOOLS = new Set(["list_attachments"]);
const ATTACHMENT_READ_TOOLS = new Set(["read_attachment"]);
const REMOTE_DESKTOP_READ_SCREEN_TOOLS = new Set(["remote_desktop_read_screen"]);
const TERMINAL_SEND_KEYS_TOOLS = new Set(["terminal_send_keys"]);
const SFTP_WRITE_TOOLS = new Set([
  "sftp_write_file",
  "sftp_mkdir",
  "sftp_delete",
  "sftp_rename",
  "sftp_chmod",
]);

function buildZodField(field) {
  let schema;
  if (field.type === "number") {
    schema = z.number().int().min(0);
  } else if (field.type === "stringList") {
    // Models send a real array most of the time, but some clients serialize
    // nested arrays as a JSON string. Accept both; the bridge normalizes.
    schema = z.union([z.array(z.string()), z.string()]);
  } else if (field.type === "jsonArray") {
    // Array of objects (e.g. terminal_send_keys actions), or its JSON string.
    // Items are validated by the handler, which reports `Action #N: ...`.
    schema = z.union([z.array(z.record(z.string(), z.unknown())), z.string()]);
  } else {
    schema = z.string();
  }
  if (field.description) {
    schema = schema.describe(field.description);
  }
  if (field.optional) {
    schema = schema.optional();
  }
  return schema;
}

function buildZodShapeObject(inputShape) {
  const shape = {};
  for (const [key, field] of Object.entries(inputShape || {})) {
    shape[key] = buildZodField(field);
  }
  return shape;
}

function buildZodSchema(inputShape) {
  return z.object(buildZodShapeObject(inputShape));
}

function isEmptyMcpInputShape(inputShape) {
  return Object.keys(inputShape || {}).length === 0;
}

function formatRpcError(result) {
  if (result?.error) return `Error: ${result.error}`;
  if (result?.code) return `Error: Operation failed (${result.code})`;
  return "Error: Operation failed";
}

/**
 * True when the RPC result carries command-run evidence (output and/or exit
 * code). Non-zero exits from PTY exec set ok:false without an error string —
 * that is still a completed command, not an operational failure.
 */
function hasTerminalExecuteEvidence(result) {
  if (!result || typeof result !== "object") return false;
  if (typeof result.stdout === "string" && result.stdout.length > 0) return true;
  if (typeof result.stderr === "string" && result.stderr.length > 0) return true;
  return result.exitCode != null;
}

function formatTerminalExecuteResult(result) {
  const parts = [];
  if (result?.stdout) parts.push(result.stdout);
  if (result?.stderr) parts.push(`[stderr] ${result.stderr}`);
  if (result?.exitCode != null) {
    parts.push(`[exit code: ${result.exitCode}]`);
  }
  if (result?.error) parts.push(`[error] ${result.error}`);
  return parts.join("\n");
}

// Align with Catty executor wording when a command ran but produced no text.
const TERMINAL_EXECUTE_NO_OUTPUT_TEXT = "Command completed (no output)";

// Matches READINESS_UNKNOWN in electron/bridges/ai/shellReadinessState.cjs.
// Kept as a literal to avoid a capabilities -> bridges dependency; a test
// asserts the two stay in sync.
const SHELL_READINESS_UNKNOWN_CODE = "SHELL_READINESS_UNKNOWN";

/**
 * Format terminal_execute for MCP clients.
 * Match Catty semantics: when the command actually ran, always surface
 * stdout/stderr/exitCode so the model can judge the failure. Only pure
 * operational failures (session missing, blocked, etc.) become a bare
 * "Error: …" payload. See issue #2718.
 *
 * Successful empty results (serial/network raw PTY often returns ok:true with
 * empty stdout/stderr and exitCode:null) must NOT fall back to
 * "Error: Operation failed" — Codex P2 on PR #2724.
 */
function formatTerminalExecuteMcpResponse(result) {
  if (!result || typeof result !== "object") {
    return { content: [{ type: "text", text: formatRpcError(result) }], isError: true };
  }

  // #4195: an unrecognized prompt on a live shell is an actionable,
  // non-terminal state, not a fatal tool error. The exec gate already refused
  // to send the command; surface the honest + viable-path hint as a NORMAL
  // tool result (no isError) so the agent inspects / re-checks / confirms
  // instead of treating the session as permanently bricked (cf. #3935, where
  // shellReady became advisory). Never claim the command ran.
  if (result.code === SHELL_READINESS_UNKNOWN_CODE) {
    return {
      content: [{ type: "text", text: result.error || "Shell readiness unknown; no command was sent." }],
    };
  }

  // Operational failure with no command evidence (session not found, busy, blocked…).
  if (result.ok === false && !hasTerminalExecuteEvidence(result)) {
    return { content: [{ type: "text", text: formatRpcError(result) }], isError: true };
  }

  // Empty successful payloads (serial/raw PTY): neutral text.
  // Never fall back to formatRpcError here — that mislabels silent successes (#2724 P2).
  // When result.error is set, formatTerminalExecuteResult already includes `[error] …`.
  const text = formatTerminalExecuteResult(result) || TERMINAL_EXECUTE_NO_OUTPUT_TEXT;
  // Mark isError only for operational/runtime failures that include an error
  // string (timeout, cancel, stream lost). Non-zero exit alone is success of
  // the tool call with a failed command — same as Catty ok:true + exitCode.
  if (result.ok === false && result.error) {
    return { content: [{ type: "text", text }], isError: true };
  }
  return { content: [{ type: "text", text }] };
}

const SEND_KEYS_WAIT_TEXT = Object.freeze({
  quiet: "Wait: screen quiet",
  timeout: "Wait: timed out",
  cancelled: "Wait: stopped (chat cancelled)",
});

/** Plain-text result for terminal_send_keys: what was sent, the wait outcome, the screen. */
function formatTerminalSendKeysMcpResponse(result) {
  if (!result || typeof result !== "object" || result.ok === false) {
    return { content: [{ type: "text", text: formatRpcError(result) }], isError: true };
  }
  // The echo shows how the actions were read ("yes" typed, Enter a key).
  const lines = [typeof result.echo === "string" && result.echo
    ? `Sent: ${result.echo}`
    : `Sent ${Number(result.sent) || 0} key(s).`];
  if (result.wait === "matched") lines.push(`Wait: matched ${JSON.stringify(String(result.matched ?? ""))}`);
  else if (SEND_KEYS_WAIT_TEXT[result.wait]) lines.push(SEND_KEYS_WAIT_TEXT[result.wait]);
  const screen = result.screen;
  if (screen && typeof screen === "object") {
    if (screen.ok === false) {
      lines.push(`[screen unavailable] ${screen.error || "read failed"}`);
    } else if (typeof screen.content === "string") {
      lines.push(screen.alternateScreen ? "Screen (full-screen program):" : "Screen:");
      lines.push(screen.content);
    }
  }
  return { content: [{ type: "text", text: lines.join("\n") }] };
}

function createToolHandler(toolDef, deps) {
  const {
    rpcCall,
    scopeParams,
    guardWriteOperation,
    catalogDescription,
  } = deps;
  const { mcpTool, rpcMethod, description, inputShape, policy } = toolDef;

  return async (args) => {
    if (TERMINAL_EXECUTE_TOOLS.has(mcpTool) || TERMINAL_START_TOOLS.has(mcpTool)) {
      const { sessionId, command } = args;
      const guardErr = guardWriteOperation(command, { skipBlocklist: true });
      if (guardErr) {
        return { content: [{ type: "text", text: `Error: ${guardErr}` }], isError: true };
      }
      const result = await rpcCall(rpcMethod, { ...scopeParams, sessionId, command });
      if (TERMINAL_START_TOOLS.has(mcpTool)) {
        if (!result?.ok) {
          return { content: [{ type: "text", text: formatRpcError(result) }], isError: true };
        }
        return {
          content: [{
            type: "text",
            text: JSON.stringify({
              jobId: result.jobId,
              sessionId: result.sessionId,
              status: result.status,
              startedAt: result.startedAt,
              outputMode: result.outputMode,
              recommendedPollIntervalMs: result.recommendedPollIntervalMs,
            }, null, 2),
          }],
        };
      }
      return formatTerminalExecuteMcpResponse(result);
    }

    if (TERMINAL_POLL_TOOLS.has(mcpTool) || TERMINAL_STOP_TOOLS.has(mcpTool)) {
      const params = TERMINAL_POLL_TOOLS.has(mcpTool)
        ? { ...scopeParams, jobId: args.jobId, offset: args.offset || 0 }
        : { ...scopeParams, jobId: args.jobId };
      const result = await rpcCall(rpcMethod, params);
      if (!result.ok) {
        return { content: [{ type: "text", text: formatRpcError(result) }], isError: true };
      }
      return { content: [{ type: "text", text: JSON.stringify(result, null, 2) }] };
    }

    if (SESSION_CLOSE_TOOLS.has(mcpTool)) {
      const result = await rpcCall(rpcMethod, { ...scopeParams, sessionId: args.sessionId });
      if (!result.ok) {
        return { content: [{ type: "text", text: formatRpcError(result) }], isError: true };
      }
      return { content: [{ type: "text", text: JSON.stringify(result, null, 2) }] };
    }

    if (CONTEXT_TOOLS.has(mcpTool)) {
      const ctx = await rpcCall(rpcMethod, scopeParams);
      return { content: [{ type: "text", text: JSON.stringify(ctx, null, 2) }] };
    }

    if (ATTACHMENT_LIST_TOOLS.has(mcpTool)) {
      const result = await rpcCall(rpcMethod, scopeParams);
      if (!result.ok) {
        return {
          content: [{ type: "text", text: formatRpcError(result) }],
          isError: true,
        };
      }
      return {
        content: [{ type: "text", text: JSON.stringify(result.attachments || [], null, 2) }],
      };
    }

    if (ATTACHMENT_READ_TOOLS.has(mcpTool)) {
      const { filePath, filename } = args;
      const result = await rpcCall(rpcMethod, { ...scopeParams, filePath, filename });
      if (!result.ok) {
        return {
          content: [{ type: "text", text: formatRpcError(result) }],
          isError: true,
        };
      }
      const payload = {
        filename: result.filename,
        mediaType: result.mediaType,
        filePath: result.filePath,
        sizeBytes: result.sizeBytes,
        ...(result.text != null ? { text: result.text } : { base64Data: result.base64Data }),
      };
      return { content: [{ type: "text", text: JSON.stringify(payload, null, 2) }] };
    }

    if (REMOTE_DESKTOP_READ_SCREEN_TOOLS.has(mcpTool)) {
      const result = await rpcCall(rpcMethod, { ...scopeParams, ...args });
      if (!result || typeof result !== "object" || result.ok === false) {
        return {
          content: [{ type: "text", text: formatRpcError(result) }],
          isError: true,
        };
      }
      const { base64Data, ...meta } = result;
      const content = [{ type: "text", text: JSON.stringify(meta, null, 2) }];
      if (typeof base64Data === "string" && base64Data.length > 0) {
        content.push({
          type: "image",
          data: base64Data,
          mimeType: typeof result.mediaType === "string" && result.mediaType ? result.mediaType : "image/jpeg",
        });
      }
      return { content };
    }

    if (TERMINAL_SEND_KEYS_TOOLS.has(mcpTool)) {
      if (typeof deps.isSendKeysEnabled === "function" && !deps.isSendKeysEnabled()) {
        return {
          content: [{ type: "text", text: "Error: terminal_send_keys is disabled. Enable \"Allow AI to send keystrokes\" in Settings → AI → Safety." }],
          isError: true,
        };
      }
      const guardErr = guardWriteOperation("", { skipBlocklist: true });
      if (guardErr) {
        return { content: [{ type: "text", text: `Error: ${guardErr}` }], isError: true };
      }
      const result = await rpcCall(rpcMethod, { ...scopeParams, ...args });
      return formatTerminalSendKeysMcpResponse(result);
    }

    // Writes that must stay available in observer mode (stops) declare it in the
    // catalog; the bridge enforces the same policy again.
    if (policy?.write && !policy.bypassesObserverBlock) {
      const guardErr = guardWriteOperation("", { skipBlocklist: true });
      if (guardErr) {
        return { content: [{ type: "text", text: `Error: ${guardErr}` }], isError: true };
      }
    }

    const result = await rpcCall(rpcMethod, { ...scopeParams, ...args });
    if (result && typeof result === "object" && result.ok === false) {
      return {
        content: [{ type: "text", text: formatRpcError(result) }],
        isError: true,
      };
    }
    return {
      content: [{ type: "text", text: JSON.stringify(result, null, 2) }],
    };
  };
}

/** Register one catalog tool and return the SDK handle (enable/disable/remove). */
function registerMcpTool(server, deps, toolDef) {
  if (!toolDef?.mcpTool || !toolDef.rpcMethod) return null;
  const handler = createToolHandler(toolDef, deps);
  const toolDescription = deps.catalogDescription(toolDef.mcpTool, toolDef.description);
  // Empty Zod objects reject omitted `arguments`. MCP allows omitting them
  // for no-arg tools; skip the schema so both omitted and {} are valid.
  if (isEmptyMcpInputShape(toolDef.inputShape)) {
    return server.tool(toolDef.mcpTool, toolDescription, async () => handler({}));
  }
  return server.tool(toolDef.mcpTool, toolDescription, buildZodShapeObject(toolDef.inputShape), handler);
}

function registerMcpTools(server, deps, tools = listMcpTools()) {
  for (const toolDef of tools) {
    registerMcpTool(server, deps, toolDef);
  }
  return tools.length;
}

module.exports = {
  buildZodSchema,
  buildZodShapeObject,
  isEmptyMcpInputShape,
  formatRpcError,
  formatTerminalExecuteResult,
  formatTerminalExecuteMcpResponse,
  hasTerminalExecuteEvidence,
  registerMcpTool,
  registerMcpTools,
  SFTP_WRITE_TOOLS,
};
