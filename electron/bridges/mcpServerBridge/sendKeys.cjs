"use strict";

/**
 * terminal_send_keys (MCP only). Contract: docs/features/terminal-send-keys.md
 *
 * Runs typed actions ({type:"type"|"key"|"wait"}) in the renderer that owns the
 * session, so keys are encoded exactly like a real keypress (application
 * cursor mode, backspace mapping, Ctrl+C interrupt path). Then optionally waits
 * for a prompt (waitFor) or a quiet screen (quietMs) and returns the screen.
 *
 * Gated by Settings → AI → Safety → "Allow AI to send keystrokes". By design
 * it does not check shell readiness or the command blocklist; it only refuses
 * states where injected input would corrupt something else (a blocking
 * terminal_execute, a file transfer, or another send on the same session).
 */

const SEND_KEYS_MAX_ACTIONS = 32;
const SEND_KEYS_DEFAULT_SETTLE_MS = 400;
const SEND_KEYS_DEFAULT_TIMEOUT_MS = 10_000;
const SEND_KEYS_MAX_TIMEOUT_MS = 30_000;
const SEND_KEYS_MIN_QUIET_MS = 200;
const SEND_KEYS_POLL_MS = 250;
const SEND_KEYS_MAX_WAIT_FOR = 10;
const SEND_KEYS_MAX_WAIT_FOR_CHARS = 200;
const SEND_KEYS_MAX_KEY_DELAY_MS = 500;
const SEND_KEYS_SERIAL_DEFAULT_KEY_DELAY_MS = 20;
// Renderer pacing is capped at 15 s by the codec; leave room for IPC.
const SEND_KEYS_RENDERER_TIMEOUT_MS = 25_000;
const SEND_KEYS_CANCEL_TIMEOUT_MS = 5000;

const SEND_KEYS_DISABLED_MESSAGE =
  "terminal_send_keys is disabled. The user can enable \"Allow AI to send keystrokes\" in Settings → AI → Safety.";

function clampInt(value, min, max, fallback) {
  const n = Number(value);
  if (!Number.isFinite(n)) return fallback;
  return Math.min(max, Math.max(min, Math.floor(n)));
}

/** Blank rows and trailing spaces under a short screen cost tokens and say nothing. */
function trimScreenText(text) {
  return String(text || "").replace(/[ \t]+$/gm, "").replace(/\n+$/, "");
}

/** Accept an array or a JSON array string; the renderer validates each action. */
function normalizeActionsInput(raw) {
  let actions = raw;
  if (typeof actions === "string") {
    try {
      actions = JSON.parse(actions.trim());
    } catch {
      return { ok: false, error: "actions must be an array such as [{\"type\":\"key\",\"key\":\"Enter\"}]." };
    }
  }
  if (!Array.isArray(actions) || actions.length === 0) {
    return { ok: false, error: `actions must be an array of 1-${SEND_KEYS_MAX_ACTIONS} actions.` };
  }
  if (actions.length > SEND_KEYS_MAX_ACTIONS) {
    return { ok: false, error: `Too many actions (${actions.length}). Maximum is ${SEND_KEYS_MAX_ACTIONS} per call.` };
  }
  return { ok: true, actions };
}

/** waitFor: plain substrings (never regex, which could stall the main process). */
function normalizeWaitFor(raw) {
  if (raw == null || raw === "") return { ok: true, patterns: [] };
  let list = raw;
  if (typeof list === "string") {
    const trimmed = list.trim();
    let parsed = null;
    if (trimmed.startsWith("[")) {
      try {
        parsed = JSON.parse(trimmed);
      } catch {
        parsed = null;
      }
    }
    // A prompt such as "[1]" or "[Y/n]" is literal text, not a JSON list.
    list = Array.isArray(parsed) && parsed.every((item) => typeof item === "string") ? parsed : [list];
  }
  if (!Array.isArray(list)) return { ok: false, error: "waitFor must be a string or an array of strings." };
  if (list.length > SEND_KEYS_MAX_WAIT_FOR) {
    return { ok: false, error: `waitFor may contain at most ${SEND_KEYS_MAX_WAIT_FOR} strings.` };
  }
  const patterns = [];
  for (const item of list) {
    if (typeof item !== "string" || item.length === 0 || item.length > SEND_KEYS_MAX_WAIT_FOR_CHARS) {
      return { ok: false, error: `Each waitFor entry must be a string of 1-${SEND_KEYS_MAX_WAIT_FOR_CHARS} characters.` };
    }
    patterns.push(item);
  }
  return { ok: true, patterns };
}

function countOccurrences(text, pattern) {
  let count = 0;
  for (let at = text.indexOf(pattern); at !== -1; at = text.indexOf(pattern, at + pattern.length)) count += 1;
  return count;
}

/** Lines ending at the cursor; snapshot readers (no cursor) give the screen. */
function cursorTail(screen) {
  if (typeof screen?.readinessContext === "string") return screen.readinessContext;
  const content = typeof screen?.content === "string" ? screen.content : "";
  return content.replace(/(\n[ \t]*)+$/, "");
}

/**
 * The cursor has not left the line it was on before the keys: the lines above
 * are unchanged and the line only gained text (the echo of what was typed).
 */
function onSameCursorLine(tail, beforeTail) {
  if (typeof beforeTail !== "string") return false;
  const now = tail.split("\n");
  const before = beforeTail.split("\n");
  const line = now.pop();
  const beforeLine = before.pop();
  return now.join("\n") === before.join("\n") && line.startsWith(beforeLine.trimEnd());
}

/**
 * The first waitFor pattern the screen now shows, compared with `before`, the
 * screen read just before the keys were sent. A program waiting for input has
 * the cursor on its prompt, so a pattern on the cursor line matches once the
 * cursor has moved on from the line it was on: the prompt that was just
 * answered never matches, even before its echo arrives. A pattern also matches
 * when it appears more often than before plus in the typed text (its echo):
 * output that already scrolled past the cursor. Full-screen programs
 * (alternate screen) have no prompt line: match the whole screen once it
 * differs from the one before the keys.
 */
function matchWaitFor(screen, patterns, before, typedTexts = []) {
  if (!screen || screen.ok === false) return undefined;
  const content = typeof screen.content === "string" ? screen.content : "";
  const beforeContent = typeof before?.content === "string" ? before.content : "";
  if (screen.alternateScreen === true) {
    return content !== beforeContent ? patterns.find((pattern) => content.includes(pattern)) : undefined;
  }
  const tail = cursorTail(screen);
  const cursorLine = onSameCursorLine(tail, before ? cursorTail(before) : undefined)
    ? ""
    : tail.slice(tail.lastIndexOf("\n") + 1);
  return patterns.find((pattern) => cursorLine.includes(pattern)
    || countOccurrences(content, pattern) > typedTexts.reduce(
      (sum, text) => sum + countOccurrences(text, pattern),
      countOccurrences(beforeContent, pattern),
    ));
}

/**
 * @param {object} deps
 * @param {() => boolean} deps.isEnabled
 * @param {(sessionId: string, chatSessionId?: string, scopedSessionIds?: string[]) => string | null} deps.validateSessionScope
 * @param {(sessionId: string, chatSessionId?: string) => string} deps.getSessionProtocol
 * @param {(sessionId: string) => boolean} deps.isSessionClosing
 * @param {(sessionId: string) => ({ kind?: string } | null | undefined)} deps.getActiveExecution
 * @param {(sessionId: string) => boolean} deps.isCommandPending A command (single
 *   or bulk) holds the session while it awaits approval or starts.
 * @param {Set<string>} deps.activeSends Sessions with a send in progress; shared
 *   with command reservations so no command starts mid-send.
 * @param {(sessionId: string) => Promise<boolean>} deps.isTransferActive
 * @param {(sessionId: string) => ({ ok: true, webContents?: unknown } | { ok: false, error: string })} deps.resolveOwner
 * @param {(op: string, params: object, options: object) => Promise<any>} deps.invokeRenderer
 * @param {(params: object, options?: object) => Promise<any>} deps.readContext
 * @param {(chatSessionId?: string) => boolean} [deps.isCancelled]
 * @param {(ms: number) => Promise<void>} [deps.sleep]
 * @param {() => number} [deps.now]
 */
function createSendKeysHandler(deps) {
  const sleep = deps.sleep || ((ms) => new Promise((resolve) => setTimeout(resolve, ms)));
  const now = deps.now || (() => Date.now());
  const isCancelled = deps.isCancelled || (() => false);
  // One send per session at a time: parallel tool calls must not interleave keys.
  const activeSessions = deps.activeSends;
  /** sessionId -> { chatSessionId, webContents } while the renderer sends keys. */
  const inFlight = new Map();

  async function readScreen(sessionId, params) {
    try {
      return await deps.readContext({
        sessionId,
        chatSessionId: params.chatSessionId,
        scopedSessionIds: params.scopedSessionIds,
        range: "viewport",
      }, { includeReadinessContext: true });
    } catch (err) {
      return { ok: false, error: err?.message || String(err) };
    }
  }

  async function waitForScreen(sessionId, params, wait) {
    const deadline = now() + wait.timeoutMs;
    let lastContent = null;
    let lastChangeAt = now();
    let screen = null;
    for (;;) {
      await sleep(SEND_KEYS_POLL_MS);
      screen = await readScreen(sessionId, params);
      if (screen?.ok !== false) {
        const matched = matchWaitFor(screen, wait.patterns, wait.before, wait.typedTexts);
        if (matched !== undefined) return { screen, status: "matched", matched };
        const content = typeof screen.content === "string" ? screen.content : "";
        if (content !== lastContent) {
          lastContent = content;
          lastChangeAt = now();
        } else if (wait.quietMs > 0 && now() - lastChangeAt >= wait.quietMs) {
          return { screen, status: "quiet" };
        }
      }
      if (isCancelled(params.chatSessionId)) return { screen, status: "cancelled" };
      if (now() >= deadline) return { screen, status: "timeout" };
    }
  }

  async function run(params, sessionId, protocol, actions, wait) {
    const owner = deps.resolveOwner(sessionId);
    if (!owner.ok) return { ok: false, error: owner.error };

    const keyDelayMs = clampInt(
      params.keyDelayMs,
      0,
      SEND_KEYS_MAX_KEY_DELAY_MS,
      protocol === "serial" ? SEND_KEYS_SERIAL_DEFAULT_KEY_DELAY_MS : 0,
    );

    // The pre-send screen lets a match ignore text that was already showing.
    const before = wait.active ? await readScreen(sessionId, params) : null;
    wait.before = before?.ok === false ? null : before;

    if (isCancelled(params.chatSessionId)) {
      return { ok: false, code: "CANCELLED", error: "The chat was stopped; no keys were sent." };
    }
    // Recorded so a Stop (cancelForChat) can reach the renderer mid-send.
    inFlight.set(sessionId, { chatSessionId: params.chatSessionId, webContents: owner.webContents });
    let written;
    try {
      written = await deps.invokeRenderer("terminal.sendKeys", {
        sessionId,
        actions,
        keyDelayMs,
      }, {
        webContents: owner.webContents,
        timeoutMs: SEND_KEYS_RENDERER_TIMEOUT_MS,
      });
    } finally {
      inFlight.delete(sessionId);
    }
    if (!written || written.ok !== true) {
      return {
        ok: false,
        ...(written?.code ? { code: written.code } : {}),
        ...(Number.isFinite(written?.sent) && written.sent > 0 ? { sent: written.sent } : {}),
        error: written?.error || "Failed to send keys to the terminal.",
      };
    }

    const result = {
      ok: true,
      sessionId,
      sent: Number.isFinite(written.sent) ? written.sent : 0,
      ...(typeof written.echo === "string" && written.echo ? { echo: written.echo } : {}),
    };

    let screen;
    if (wait.active) {
      const outcome = await waitForScreen(sessionId, params, wait);
      screen = outcome.screen;
      result.wait = outcome.status;
      if (outcome.matched !== undefined) result.matched = outcome.matched;
    } else {
      await sleep(SEND_KEYS_DEFAULT_SETTLE_MS);
      screen = await readScreen(sessionId, params);
    }
    if (screen && typeof screen === "object") {
      result.screen = screen.ok === false
        ? { ok: false, error: screen.error || "Screen read failed." }
        : { ok: true, content: trimScreenText(screen.content), alternateScreen: screen.alternateScreen === true };
    }
    return result;
  }

  /**
   * Stop the chat's sends in progress: their renderers skip the keys still to
   * be sent. Called from the bridge's chat cancellation (Stop).
   */
  function cancelForChat(chatSessionId) {
    for (const [sessionId, send] of inFlight) {
      if (!chatSessionId || send.chatSessionId !== chatSessionId) continue;
      Promise.resolve(deps.invokeRenderer("terminal.sendKeys.cancel", { sessionId }, {
        webContents: send.webContents,
        timeoutMs: SEND_KEYS_CANCEL_TIMEOUT_MS,
      })).catch(() => {});
    }
  }

  async function handleSendKeys(params = {}) {
    if (!deps.isEnabled()) {
      return { ok: false, code: "SEND_KEYS_DISABLED", error: SEND_KEYS_DISABLED_MESSAGE };
    }

    // Required (never inferred from the scope) so the approval card names the
    // terminal that receives the keys.
    const sessionId = typeof params.sessionId === "string" ? params.sessionId.trim() : "";
    if (!sessionId) return { ok: false, error: "sessionId is required." };
    const scopeError = deps.validateSessionScope(sessionId, params.chatSessionId, params.scopedSessionIds);
    if (scopeError) return { ok: false, error: scopeError };

    const protocol = String(deps.getSessionProtocol(sessionId, params.chatSessionId) || "").toLowerCase();
    if (protocol === "vnc" || protocol === "rdp") {
      return {
        ok: false,
        error: `Remote desktop (${protocol.toUpperCase()}) sessions are graphical and do not accept terminal keystrokes. Use remote_desktop_act.`,
      };
    }
    if (deps.isSessionClosing(sessionId)) {
      return { ok: false, error: `Session "${sessionId}" is closing.` };
    }

    const parsedActions = normalizeActionsInput(params.actions);
    if (!parsedActions.ok) return { ok: false, code: "INVALID_ACTIONS", error: parsedActions.error };
    const parsedWaitFor = normalizeWaitFor(params.waitFor);
    if (!parsedWaitFor.ok) return { ok: false, code: "INVALID_WAIT_FOR", error: parsedWaitFor.error };
    // 0 or absent turns quiet-waiting off; small positive values are raised.
    const quietMs = Number(params.quietMs) > 0
      ? clampInt(params.quietMs, SEND_KEYS_MIN_QUIET_MS, SEND_KEYS_MAX_TIMEOUT_MS, 0)
      : 0;
    const wait = {
      active: parsedWaitFor.patterns.length > 0 || quietMs > 0,
      patterns: parsedWaitFor.patterns,
      quietMs,
      timeoutMs: clampInt(params.timeoutMs, SEND_KEYS_POLL_MS, SEND_KEYS_MAX_TIMEOUT_MS, SEND_KEYS_DEFAULT_TIMEOUT_MS),
      before: null,
      typedTexts: parsedActions.actions
        .filter((action) => action?.type === "type" && typeof action.text === "string")
        .map((action) => action.text),
    };

    // A blocking terminal_execute parses its own markers out of the output;
    // injected keys would corrupt that. terminal_start jobs are the main use
    // case (answering apt/dpkg prompts), so they stay allowed.
    const active = deps.getActiveExecution(sessionId);
    if (active && active.kind !== "job") {
      return {
        ok: false,
        code: "SESSION_BUSY",
        error: "A terminal_execute command is running on this session. Wait for it to finish, or run interactive commands with terminal_start and answer them with terminal_send_keys.",
      };
    }
    // A command awaiting approval or starting would begin mid-send once it is
    // allowed; let it start first (keys may then answer a terminal_start job).
    if (deps.isCommandPending(sessionId)) {
      return {
        ok: false,
        code: "SESSION_BUSY",
        error: "A command on this session is awaiting approval or starting. Wait for it, then send keys.",
      };
    }
    if (activeSessions.has(sessionId)) {
      return {
        ok: false,
        code: "SEND_IN_PROGRESS",
        error: "Another terminal_send_keys call is running on this session. Send actions for one session in a single call, one call at a time.",
      };
    }
    activeSessions.add(sessionId);
    try {
      if (await deps.isTransferActive(sessionId)) {
        return {
          ok: false,
          code: "TRANSFER_ACTIVE",
          error: "A ZMODEM/YMODEM file transfer is running on this session; terminal input is blocked until it finishes.",
        };
      }
      return await run(params, sessionId, protocol, parsedActions.actions, wait);
    } finally {
      activeSessions.delete(sessionId);
    }
  }

  return Object.assign(handleSendKeys, { cancelForChat });
}

module.exports = {
  SEND_KEYS_DISABLED_MESSAGE,
  SEND_KEYS_SERIAL_DEFAULT_KEY_DELAY_MS,
  createSendKeysHandler,
  normalizeActionsInput,
  normalizeWaitFor,
  trimScreenText,
  matchWaitFor,
};
