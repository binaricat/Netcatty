/**
 * MCP Server Bridge — TCP host in Electron main process
 *
 * Starts a local TCP server that the netcatty-mcp-server.cjs child process
 * connects to. Handles JSON-RPC calls by dispatching to real terminal sessions.
 */
"use strict";

const net = require("node:net");
const crypto = require("node:crypto");
const fs = require("node:fs");
const path = require("node:path");
let _pluginAgentDelegations = null;
function getPluginAgentDelegations() {
  if (!_pluginAgentDelegations) {
    const { PluginAgentMcpDelegations } = require("../plugins/agent/mcpDelegation.cjs");
    _pluginAgentDelegations = new PluginAgentMcpDelegations();
  }
  return _pluginAgentDelegations;
}
const pluginAgentDelegations = {
  authenticate: (token, socket) => _pluginAgentDelegations?.authenticate(token, socket) ?? false,
  boundChat: (socket) => _pluginAgentDelegations?.boundChat(socket) ?? null,
  isReserved: (chatSessionId) => _pluginAgentDelegations?.isReserved(chatSessionId) ?? false,
  isApproved: (context) => _pluginAgentDelegations?.isApproved(context) ?? false,
  dispatch: (...args) => getPluginAgentDelegations().dispatch(...args),
  shutdown: () => _pluginAgentDelegations?.shutdown(),
  register: (...args) => getPluginAgentDelegations().register(...args),
  configuration: (...args) => getPluginAgentDelegations().configuration(...args),
  assertCaller: (...args) => getPluginAgentDelegations().assertCaller(...args),
  onRelease: (...args) => getPluginAgentDelegations().onRelease(...args),
  beginModelRequest: (...args) => getPluginAgentDelegations().beginModelRequest(...args),
};
const { existsSync } = require("node:fs");

let _shellUtils = null;
const getShellUtils = () => (_shellUtils ??= require("./ai/shellUtils.cjs"));
const toUnpackedAsarPath = (...args) => getShellUtils().toUnpackedAsarPath(...args);
const getFreshIdlePrompt = (...args) => getShellUtils().getFreshIdlePrompt(...args);
const getVisibleIdlePrompt = (...args) => getShellUtils().getVisibleIdlePrompt(...args);
const formatSyntheticEcho = (...args) => getShellUtils().formatSyntheticEcho(...args);
const { appendVaultAgentGuidance } = require("../shared/vaultAgentGuidance.cjs");
let _commandSafety = null;
const getCommandSafety = () => (_commandSafety ??= require("./ai/commandSafety.cjs"));
const checkBlocklistForShell = (...args) => getCommandSafety().checkBlocklistForShell(...args);
const checkBlocklistCommonOnly = (...args) => getCommandSafety().checkBlocklistCommonOnly(...args);
const resolveSessionBlocklistShellKind = (...args) => getCommandSafety().resolveSessionBlocklistShellKind(...args);
let _ptyExec = null;
const getPtyExec = () => (_ptyExec ??= require("./ai/ptyExec.cjs"));
const execViaPty = (...args) => getPtyExec().execViaPty(...args);
const startPtyJob = (...args) => getPtyExec().startPtyJob(...args);
const execViaChannel = (...args) => getPtyExec().execViaChannel(...args);
const execViaRawPty = (...args) => getPtyExec().execViaRawPty(...args);
const { emitJobDiag } = require("./ai/jobStartupDiagnostics.cjs");
const { safeSend } = require("./ipcUtils.cjs");
const { emitTerminalSessionData } = require("./emitTerminalSessionData.cjs");
const { getCliDiscoveryFilePath } = require("../cli/discoveryPath.cjs");
const { EXTERNAL_MCP_CHAT_SESSION_ID } = require("../cli/externalMcpDiscoveryPath.cjs");
const { syncExternalMcpApprovalAttention } = require("./windowAttention.cjs");
const sftpBridge = require("./sftpBridge.cjs");
const portForwardingBridge = require("./portForwardingBridge.cjs");

const DEBUG_MCP = process.env.NETCATTY_MCP_DEBUG === "1";

/** Optional external-MCP activity / host-ready hooks (set by externalMcpController). */
let externalMcpActivityHook = null;
let externalMcpHostReadyHook = null;

function debugLog(...args) {
  if (!DEBUG_MCP) return;
  console.error("[MCP Bridge:debug]", ...args);
}

let sessions = null;   // Map<sessionId, { sshClient, stream, pty, proc, conn, ... }>
let terminalWorkerManager = null;
let fileTransferBridge = null;
let tcpServer = null;
let tcpPort = null;
let authToken = null;  // Random token generated when TCP server starts
// Dedicated token for External MCP discovery. Rotated on enable/disable so a
// stale discovery file cannot keep writing after External MCP is turned off.
let externalAuthToken = null;
let pendingHostStart = null; // { promise, server, cancel }
let electronModule = null;
// Resolved on demand rather than frozen at load time. The path used to be
// captured here, so merely requiring this module (including from `node --test`)
// inherited the INSTALLED app's live discovery file and `cleanup()` deleted it.
let cliDiscoveryFilePathOverride = null;
function getActiveCliDiscoveryFilePath() {
  return cliDiscoveryFilePathOverride || getCliDiscoveryFilePath();
}
let discoverySelfHealTimer = null;
const DISCOVERY_SELF_HEAL_INTERVAL_MS = 15000;

// Track which sockets have completed authentication
const authenticatedSockets = new WeakSet();
const managedPrivacyScopes = new WeakMap();
let _aiPrivacyService = null;
function getAiPrivacyService() {
  if (!_aiPrivacyService) _aiPrivacyService = require("../shared/aiPrivacyService.cjs");
  return _aiPrivacyService;
}
const { createManagedPrivacyBoundary } = require("../shared/managedPrivacyBoundary.cjs");
// Sockets authenticated with the External MCP token (or that used the reserved scope).
const externalMcpSockets = new Set();
const sessionApprovedExternalSockets = new WeakSet();

function markExternalMcpSocket(socket) {
  if (!socket || socket.destroyed) return;
  externalMcpSockets.add(socket);
  if (!socket.__netcattyExternalMcpCleanupBound) {
    socket.__netcattyExternalMcpCleanupBound = true;
    const cleanup = () => {
      externalMcpSockets.delete(socket);
      sessionApprovedExternalSockets.delete(socket);
      clearPendingApprovalsForSocket(socket);
    };
    socket.once("close", cleanup);
    socket.once("end", cleanup);
    socket.once("error", cleanup);
  }
}

function attachExternalMcpClient(client) {
  markExternalMcpSocket(client);
  return () => {
    if (!client || client.destroyed) return;
    client.destroyed = true;
    try {
      client.emit?.("close");
    } catch {
      // Synthetic HTTP clients may not be emitters.
    }
  };
}

function issueExternalMcpAuthToken() {
  externalAuthToken = crypto.randomBytes(32).toString("hex");
  return externalAuthToken;
}

function revokeExternalMcpAuthToken() {
  externalAuthToken = null;
  for (const socket of externalMcpSockets) {
    sessionApprovedExternalSockets.delete(socket);
  }
}

function getExternalMcpAuthToken() {
  return externalAuthToken;
}

function disconnectExternalMcpClients() {
  // Prefer soft revoke: keep long-lived stdio MCP TCP sockets alive so
  // re-enable can resume without restarting Codex/Claude/Grok. Hard destroy
  // is reserved for process shutdown paths that call this intentionally.
  for (const socket of Array.from(externalMcpSockets)) {
    externalMcpSockets.delete(socket);
    sessionApprovedExternalSockets.delete(socket);
    try {
      if (!socket.destroyed) socket.destroy();
    } catch {
      // Ignore destroy failures while revoking external clients.
    }
  }
}

// Per-scope metadata: chatSessionId → { sessionIds: string[], metadata: Map<sessionId, meta> }
// Each chat session only sees the hosts registered for its scope.
const scopedMetadata = new Map();
let liveSessionMetadata = new Map();
let sessionMetadataRevision = 0;
let terminalSessionCloseRevision = 0;
const closedTerminalSessionRevisions = new Map();
const MAX_CLOSED_TERMINAL_SESSION_REVISIONS = 2048;
const scopedAttachments = new Map(); // chatSessionId -> Map<filePath, attachment>
const { createSessionOwnershipRegistry } = require("./mcpServerBridge/sessionOwnership.cjs");
const { retainOwnedSessions, mergeRetentionMeta } = require("./mcpServerBridge/retainOwnedSessions.cjs");
const {
  createSessionIdleManager,
  normalizeSessionIdleTimeoutMinutes,
} = require("./mcpServerBridge/sessionIdleManager.cjs");
const openedSessionOwnership = createSessionOwnershipRegistry();

// Command safety checking (see ./ai/commandSafety.cjs)
let commandBlocklist = [];

// Command timeout in milliseconds (default 60s, synced from user settings)
const MAX_COMMAND_TIMEOUT_SECONDS = 24 * 60 * 60;
let commandTimeoutMs = 60000;

// Max iterations for AI agent loops (default 20, synced from user settings)
let maxIterations = 200;

// Permission mode: 'observer' | 'confirm' | 'auto' (synced from user settings)
let permissionMode = "confirm";

// Settings → AI → Safety → "Allow AI to send keystrokes" (off until the
// renderer syncs it). Gates terminal_send_keys on every MCP surface.
let sendKeysEnabled = false;

// Cached permission grants synced from renderer (confirm-mode memory table)
let permissionGrantsSnapshot = [];

// Track active PTY executions for cancellation
const activePtyExecs = new Map(); // marker → { ptyStream, cleanup }
const cancelledChatSessions = new Set();
const activeExecChatSessions = new Map(); // chatSessionId -> { sessionId, command, startedAt }
const backgroundJobs = new Map(); // jobId -> job metadata
const workerBackgroundJobs = new Map(); // jobId -> { chatSessionId, sessionId, completedAt }
const pendingWorkerJobStarts = new Map(); // sessionId -> Set<{ chatSessionId, cancelled }>
const activeSessionExecutions = new Map(); // sessionId -> { kind, startedAt, token }
// Sessions with a terminal_send_keys call in progress: no command may start
// there until it ends (keys would be typed into the command's marked stream).
const activeSendKeysSessions = new Set();
const activeSessionSftpOps = new Map(); // opId -> { chatSessionId, sessionId, cancel }
const closingTerminalSessions = new Map(); // sessionId -> overlapping close request count
const pendingSessionWriteApprovals = new Map(); // sessionId -> method
const DEFAULT_BACKGROUND_JOB_TIMEOUT_MS = 60 * 60 * 1000;
const DEFAULT_BACKGROUND_JOB_POLL_INTERVAL_MS = 30 * 1000;
const BACKGROUND_JOB_RETENTION_MS = 10 * 60 * 1000;
const MAX_BACKGROUND_JOB_OUTPUT_CHARS = 256 * 1024;
const SESSION_CLOSE_CLEANUP_TIMEOUT_MS = 5000;
let activeSftpOpSeq = 0;

// ── Approval gate (for confirm mode with SDK/MCP agents) ──
let getMainWindowFn = null; // () => BrowserWindow | null
const pendingApprovals = new Map(); // approvalId → { resolve, chatSessionId }
let approvalIdCounter = 0;

function setMainWindowGetter(fn) {
  getMainWindowFn = fn;
  debugLog("setMainWindowGetter", { hasGetter: typeof fn === "function" });
}

/**
 * Request approval from the renderer process.
 * Sends an IPC event and returns a Promise<boolean> that resolves
 * when the user approves/rejects in the UI, or auto-denies after timeout.
 */
// External SDK agents (for example Codex) may give up on MCP tool calls after
// about 120 seconds; see openai/codex#6127 ("timed out awaiting tools/call
// after 120s"). Keep the Netcatty-side approval window below that with a small
// buffer so a stale approval cannot still be accepted after the agent has
// already timed out and abandoned the call.
const { MCP_APPROVAL_TIMEOUT_MS } = require("../shared/approvalConstants.cjs");
const APPROVAL_TIMEOUT_MS = MCP_APPROVAL_TIMEOUT_MS;

function listApprovalTargetWindows() {
  const windows = [];
  const seen = new Set();
  const push = (win) => {
    if (!win || win.isDestroyed?.()) return;
    const id = win.webContents?.id;
    if (id != null && seen.has(id)) return;
    if (id != null) seen.add(id);
    windows.push(win);
  };
  try {
    if (typeof getMainWindowFn === "function") push(getMainWindowFn());
  } catch { /* ignore */ }
  try {
    const windowManager = require("./windowManager.cjs");
    push(windowManager.getSettingsWindow?.());
  } catch { /* ignore */ }
  return windows;
}

function broadcastApprovalEvent(channel, payload) {
  for (const win of listApprovalTargetWindows()) {
    try {
      win.webContents.send(channel, payload);
    } catch { /* ignore */ }
  }
}

function requestApprovalFromRenderer(toolName, args, chatSessionId, approvalContext = {}) {
  return new Promise((resolve) => {
    const { interactionKind, signal } = approvalContext;
    debugLog("requestApprovalFromRenderer", {
      toolName, args: interactionKind === "plan-review" ? undefined : args, chatSessionId,
    });
    const targets = listApprovalTargetWindows();
    if (targets.length === 0 || signal?.aborted) {
      // No renderer available — deny to preserve confirm mode safety guarantee
      resolve(false);
      return;
    }
    const approvalId = `mcp_approval_${++approvalIdCounter}_${Date.now()}`;
    // Hard ceiling from creation — must stay below external SDK tool-call
    // timeouts (~120s). Review can cancel the idle timer but not this bound.
    const absoluteExpiresAt = Date.now() + APPROVAL_TIMEOUT_MS;
    let timerId = null;

    const cancel = () => {
      if (!pendingApprovals.has(approvalId)) return;
      pendingApprovals.delete(approvalId);
      clearTimer();
      signal?.removeEventListener("abort", cancel);
      resolve(false);
      // Notify renderer(s) to remove the stale approval card
      broadcastApprovalEvent('netcatty:ai:mcp:approval-cleared', { approvalIds: [approvalId] });
      syncExternalApprovalAttention();
    };

    const clearTimer = () => {
      if (timerId != null) {
        clearTimeout(timerId);
        timerId = null;
      }
    };

    const armTimer = (ms) => {
      clearTimer();
      if (ms <= 0) {
        cancel();
        return;
      }
      timerId = setTimeout(cancel, ms);
    };

    // Auto-deny after timeout so SDK/MCP tool calls don't hang indefinitely.
    // Idle engagement cancels this arm and re-arms the absolute remainder
    // (never auto-approves; never extends past absoluteExpiresAt).
    armTimer(APPROVAL_TIMEOUT_MS);

    pendingApprovals.set(approvalId, {
      resolve: (approved) => {
        clearTimer();
        signal?.removeEventListener("abort", cancel);
        resolve(approved);
      },
      clearTimer,
      armAbsoluteTimeout: () => armTimer(absoluteExpiresAt - Date.now()),
      absoluteExpiresAt,
      idleCancelled: false,
      chatSessionId: chatSessionId || null,
      externalSocket: approvalContext.externalSocket || null,
      // Fan-out approvals are never widened to the whole external session.
      requireFresh: approvalContext.requireFreshApproval === true,
    });
    signal?.addEventListener("abort", cancel, { once: true });
    broadcastApprovalEvent('netcatty:ai:mcp:approval-request', {
      approvalId,
      toolName,
      args,
      chatSessionId: chatSessionId || undefined,
      target: approvalContext.target || undefined,
      ...(interactionKind === "plan-review" ? { interactionKind } : {}),
      // Fresh-only approvals: the card must not offer always/host/session grants,
      // which this approval can never satisfy.
      ...(approvalContext.requireFreshApproval === true ? { requireFresh: true } : {}),
      allowSession: approvalContext.requireFreshApproval !== true
        && chatSessionId === EXTERNAL_MCP_CHAT_SESSION_ID
        && externalMcpSockets.has(approvalContext.externalSocket),
    });
    syncExternalApprovalAttention();
  });
}

function resolveApprovalFromRenderer(approvalId, approved, scope = 'once') {
  debugLog("resolveApprovalFromRenderer", { approvalId, approved });
  const entry = pendingApprovals.get(approvalId);
  if (!entry) return false;
  pendingApprovals.delete(approvalId);
  const externalSocket = entry.chatSessionId === EXTERNAL_MCP_CHAT_SESSION_ID
    ? entry.externalSocket
    : null;
  const socketValid = entry.chatSessionId !== EXTERNAL_MCP_CHAT_SESSION_ID
    || Boolean(externalSocket
      && !externalSocket.destroyed
      && externalMcpSockets.has(externalSocket)
      && externalMcpActivityHook?.isEnabled?.());
  const accepted = approved === true && socketValid;
  const clearedIds = [approvalId];
  // A fan-out approval must stay a one-off decision even if a client asks for
  // session scope, and it must never be swept up by another approval's session grant.
  if (accepted && scope === 'session' && externalSocket && entry.requireFresh !== true) {
    sessionApprovedExternalSockets.add(externalSocket);
    for (const [id, pending] of pendingApprovals) {
      if (pending.externalSocket !== externalSocket) continue;
      if (pending.requireFresh === true) continue;
      pendingApprovals.delete(id);
      pending.resolve(true);
      clearedIds.push(id);
    }
  }
  entry.resolve(accepted);
  // Main + settings both receive approval requests; clear sibling cards.
  notifyRendererApprovalCleared(clearedIds);
  return socketValid;
}

function clearPendingApprovalsForSocket(socket) {
  const clearedIds = [];
  for (const [id, entry] of pendingApprovals) {
    if (entry.externalSocket !== socket) continue;
    pendingApprovals.delete(id);
    entry.resolve(false);
    clearedIds.push(id);
  }
  notifyRendererApprovalCleared(clearedIds);
}

/**
 * Drop the idle auto-deny timer after the user starts reviewing an approval card.
 * Re-arms the absolute creation deadline so a late approve cannot outlive the
 * external agent's tool-call timeout window.
 */
function cancelApprovalTimeoutFromRenderer(approvalId) {
  const entry = pendingApprovals.get(approvalId);
  if (!entry || entry.idleCancelled) return false;
  entry.idleCancelled = true;
  entry.clearTimer?.();
  entry.armAbsoluteTimeout?.();
  return true;
}

function countExternalMcpApprovals() {
  let pending = 0;
  for (const entry of pendingApprovals.values()) {
    if (entry.chatSessionId === EXTERNAL_MCP_CHAT_SESSION_ID) pending += 1;
  }
  return pending;
}

function syncExternalApprovalAttention() {
  try {
    syncExternalMcpApprovalAttention(countExternalMcpApprovals());
  } catch { /* attention must not change approval results */ }
}

function notifyRendererApprovalCleared(approvalIds) {
  if (!Array.isArray(approvalIds) || approvalIds.length === 0) return;
  broadcastApprovalEvent("netcatty:ai:mcp:approval-cleared", { approvalIds });
  syncExternalApprovalAttention();
}

/**
 * Clear pending MCP approvals, optionally scoped to a specific chatSessionId.
 * Resolves matched entries with false (denied) to unblock hanging promises.
 */
function clearPendingApprovals(chatSessionId) {
  const clearedIds = [];
  if (!chatSessionId) {
    for (const [id, entry] of pendingApprovals) {
      entry.resolve(false);
      clearedIds.push(id);
    }
    pendingApprovals.clear();
    notifyRendererApprovalCleared(clearedIds);
    return;
  }
  for (const [id, entry] of pendingApprovals) {
    if (entry.chatSessionId === chatSessionId) {
      pendingApprovals.delete(id);
      entry.resolve(false);
      clearedIds.push(id);
    }
  }
  notifyRendererApprovalCleared(clearedIds);
}

function cancelAllPtyExecs() {
  for (const [marker, entry] of activePtyExecs) {
    try {
      if (typeof entry.cancel === "function") entry.cancel();
      else entry.cleanup();
    } catch { /* ignore */ }
    activePtyExecs.delete(marker);
  }
  activePtyExecs.clear();
}

/**
 * Cancel PTY executions scoped to a specific chat session.
 * Only affects entries whose chatSessionId matches.
 */
function cancelPtyExecsForSession(chatSessionId) {
  if (!chatSessionId) return;
  for (const [marker, entry] of activePtyExecs) {
    if (entry.chatSessionId !== chatSessionId) continue;
    try {
      if (typeof entry.cancel === "function") entry.cancel();
      else entry.cleanup();
    } catch { /* ignore */ }
    activePtyExecs.delete(marker);
  }
}

const { createBackgroundJobApi } = require("./mcpServerBridge/backgroundJobs.cjs");
const backgroundJobApi = createBackgroundJobApi({
  get activeSftpOpSeq() { return activeSftpOpSeq; },
  set activeSftpOpSeq(value) { activeSftpOpSeq = value; },
  backgroundJobs, activeSessionSftpOps, activeSessionExecutions, activeSendKeysSessions, closingTerminalSessions, crypto,
  BACKGROUND_JOB_RETENTION_MS, DEFAULT_BACKGROUND_JOB_POLL_INTERVAL_MS, MAX_BACKGROUND_JOB_OUTPUT_CHARS,
  SESSION_CLOSE_CLEANUP_TIMEOUT_MS,
  debugLog, sftpBridge,
});
const {
  createBackgroundJobId,
  cancelBackgroundJobsForSession,
  cancelBackgroundJobsForTerminalSession,
  settleBackgroundJobsForTerminalSession,
  registerSftpOp,
  cancelSftpOpsForSession,
  cancelSftpOpsForTerminalSession,
  beginTerminalSessionClose,
  endTerminalSessionClose,
  cancelAllSftpOps,
  readBackgroundJobSnapshot,
  createOutputWindow,
  refreshRunningJobSnapshot,
  storeCompletedJobOutput,
  pruneCompletedBackgroundJobs,
  collapseCarriageReturns,
  serializeBackgroundJob,
  describeActiveSessionExecution,
  getSessionBusyError,
  reserveSessionExecution,
  releaseSessionExecution,
} = backgroundJobApi;

let disposeWorkerSessionClosed = null;
let drainTerminalOutputFn = null;

function init(deps) {
  sessions = deps.sessions;
  terminalWorkerManager = deps.terminalWorkerManager || null;
  drainTerminalOutputFn = typeof deps.drainTerminalOutput === "function"
    ? deps.drainTerminalOutput
    : null;
  fileTransferBridge = deps.transferBridge || null;
  electronModule = deps.electronModule || null;
  cliDiscoveryFilePathOverride = deps.cliDiscoveryFilePath || null;
  debugLog("init", { hasSessions: Boolean(sessions), hasElectron: Boolean(electronModule) });
  if (deps.commandBlocklist) {
    commandBlocklist = deps.commandBlocklist;
  }
  try { disposeWorkerSessionClosed?.dispose?.(); } catch { /* ignore */ }
  disposeWorkerSessionClosed = null;
  // Only explicit UI/tab closes drop host_open ownership. Shell "exited"
  // events (including missing/nonzero exitCode) and recoverable exits
  // (error / worker-exit / superseded / quiet transport "closed") keep
  // ownership so a disconnected tab can reconnect with the same session id.
  // Auto-close clean exits still forget ownership when the renderer closes
  // the tab and the worker emits explicit:true.
  if (typeof terminalWorkerManager?.onSessionClosed === "function") {
    disposeWorkerSessionClosed = terminalWorkerManager.onSessionClosed((event) => {
      const sessionId = event?.sessionId;
      if (!sessionId) return;
      if (event?.explicit === true) {
        forgetClosedTerminalSession(sessionId);
      }
    });
  }
}

async function listActivePortForwards() {
  if (terminalWorkerManager?.request) {
    const tunnels = await terminalWorkerManager.request(
      "netcatty:portforward:list",
      {},
      {},
    );
    return Array.isArray(tunnels) ? tunnels : [];
  }
  const tunnels = await portForwardingBridge.listPortForwards();
  return Array.isArray(tunnels) ? tunnels : [];
}

function writeCliDiscoveryFile() {
  const cliDiscoveryFilePath = getActiveCliDiscoveryFilePath();
  if (!tcpPort || !authToken || !cliDiscoveryFilePath) return;
  const payload = {
    port: tcpPort,
    token: authToken,
    pid: process.pid,
    permissionMode,
    updatedAt: new Date().toISOString(),
  };
  try {
    fs.mkdirSync(path.dirname(cliDiscoveryFilePath), { recursive: true });
    fs.writeFileSync(cliDiscoveryFilePath, `${JSON.stringify(payload, null, 2)}\n`, { mode: 0o600 });
  } catch (err) {
    console.error("[MCP Bridge] Failed to write AI CLI discovery file:", err?.message || err);
  }
}

function removeCliDiscoveryFile() {
  const cliDiscoveryFilePath = getActiveCliDiscoveryFilePath();
  if (!cliDiscoveryFilePath) return;
  try {
    fs.rmSync(cliDiscoveryFilePath, { force: true });
  } catch (err) {
    console.error("[MCP Bridge] Failed to remove AI CLI discovery file:", err?.message || err);
  }
}

function parseCliDiscoveryIsCurrent(raw) {
  try {
    const parsed = JSON.parse(raw);
    return parsed?.port === tcpPort
      && parsed?.token === authToken
      && parsed?.pid === process.pid;
  } catch {
    return false;
  }
}

function isCliDiscoveryFileCurrent() {
  const cliDiscoveryFilePath = getActiveCliDiscoveryFilePath();
  if (!cliDiscoveryFilePath) return true;
  let raw;
  try {
    raw = fs.readFileSync(cliDiscoveryFilePath, "utf8");
  } catch {
    return false;
  }
  return parseCliDiscoveryIsCurrent(raw);
}

// Self-heal: the discovery file is a runtime pointer that can be deleted
// out-of-band (cleanup tools, agent shells) while the TCP bridge is still
// listening. Rewrite it from the in-memory port/token so tool CLI does not
// report a misleading APP_NOT_RUNNING / "sessions gone" error.
function ensureCliDiscoveryFile() {
  const cliDiscoveryFilePath = getActiveCliDiscoveryFilePath();
  if (!tcpPort || !authToken || !cliDiscoveryFilePath) return;
  if (isCliDiscoveryFileCurrent()) return;
  debugLog("self-healing CLI discovery file");
  writeCliDiscoveryFile();
}

let discoverySelfHealInFlight = false;

async function ensureCliDiscoveryFileAsync() {
  if (discoverySelfHealInFlight) return;
  const cliDiscoveryFilePath = getActiveCliDiscoveryFilePath();
  const expectedTimer = discoverySelfHealTimer;
  const expectedPort = tcpPort;
  const expectedToken = authToken;
  if (!expectedPort || !expectedToken || !expectedTimer || !cliDiscoveryFilePath) return;
  discoverySelfHealInFlight = true;
  try {
    let current = false;
    try {
      const raw = await fs.promises.readFile(cliDiscoveryFilePath, "utf8");
      if (
        !tcpPort
        || !authToken
        || !discoverySelfHealTimer
        || discoverySelfHealTimer !== expectedTimer
        || tcpPort !== expectedPort
        || authToken !== expectedToken
      ) {
        return;
      }
      current = parseCliDiscoveryIsCurrent(raw);
    } catch {
      current = false;
    }
    // Re-check host liveness after async disk I/O so an in-flight tick can
    // never rewrite a discovery file already removed by shutdownHost().
    if (
      !tcpPort
      || !authToken
      || !discoverySelfHealTimer
      || discoverySelfHealTimer !== expectedTimer
      || tcpPort !== expectedPort
      || authToken !== expectedToken
    ) {
      return;
    }
    if (current) return;
    debugLog("self-healing CLI discovery file");
    writeCliDiscoveryFile();
  } finally {
    discoverySelfHealInFlight = false;
  }
}

function startDiscoverySelfHeal() {
  stopDiscoverySelfHeal();
  discoverySelfHealTimer = setInterval(() => {
    void ensureCliDiscoveryFileAsync().catch(() => {
      // Self-heal is best-effort.
    });
  }, DISCOVERY_SELF_HEAL_INTERVAL_MS);
  if (typeof discoverySelfHealTimer.unref === "function") discoverySelfHealTimer.unref();
}

function stopDiscoverySelfHeal() {
  if (!discoverySelfHealTimer) return;
  clearInterval(discoverySelfHealTimer);
  discoverySelfHealTimer = null;
}

function shutdownHost({ preserveScopedMetadata = false } = {}) {
  stopDiscoverySelfHeal();
  removeCliDiscoveryFile();
  authToken = null;
  if (pendingHostStart?.server && pendingHostStart.server !== tcpServer) {
    const inFlightStart = pendingHostStart;
    pendingHostStart = null;
    inFlightStart.cancel?.();
  }
  if (tcpServer) {
    tcpServer.close();
    tcpServer = null;
    tcpPort = null;
  }
  clearPendingApprovals();
  cancelAllPtyExecs();
  void cancelAllSftpOps();
  cancelledChatSessions.clear();
  activeExecChatSessions.clear();
  pendingSessionWriteApprovals.clear();
  if (!preserveScopedMetadata) {
    scopedMetadata.clear();
    scopedAttachments.clear();
    liveSessionMetadata.clear();
  }
  for (const [, job] of backgroundJobs) {
    try {
      job.handle?.cancel?.();
    } catch {
      // Ignore cancellation failures during cleanup
    }
  }
  backgroundJobs.clear();
  pendingWorkerJobStarts.clear();
  activeSessionExecutions.clear();
  activeSendKeysSessions.clear();
  sessionIdleManager.clearAll();
}

function echoCommandToSession(session, sessionId, command, { syntheticEcho = true } = {}) {
  if (!electronModule || !session?.webContentsId || !command) return;
  const contents = electronModule.webContents?.fromId?.(session.webContentsId);
  if (!syntheticEcho) {
    emitTerminalSessionData(contents, sessionId, formatSyntheticEcho(command), { session });
    return;
  }
  safeSend(contents, "netcatty:data", {
    sessionId,
    data: formatSyntheticEcho(command),
    syntheticEcho,
  });
}

function setCommandBlocklist(list) {
  // Stored raw; checkCommandSafetyForShell / checkCommandSafetyCommonOnly
  // split settings additions from the shell-grouped default table.
  commandBlocklist = list || [];
}

function getCommandBlocklist() {
  return [...commandBlocklist];
}

function setCommandTimeout(seconds) {
  commandTimeoutMs = Math.max(1, Math.min(MAX_COMMAND_TIMEOUT_SECONDS, seconds || 60)) * 1000;
}

function getCommandTimeoutMs() {
  return commandTimeoutMs;
}

function setSessionIdleTimeoutMinutes(minutes) {
  return sessionIdleManager.setTimeoutMinutes(
    normalizeSessionIdleTimeoutMinutes(minutes),
  );
}

function getSessionIdleTimeoutMinutes() {
  return sessionIdleManager.getTimeoutMinutes();
}

function setMaxIterations(value) {
  maxIterations = Math.max(1, Math.min(1000, Math.floor(value || 200)));
}

function getMaxIterations() {
  return maxIterations;
}

function setPermissionMode(mode) {
  if (mode === "observer" || mode === "confirm" || mode === "auto") {
    permissionMode = mode;
    writeCliDiscoveryFile();
    try {
      if (typeof externalMcpActivityHook?.onPermissionModeChanged === "function") {
        externalMcpActivityHook.onPermissionModeChanged();
      }
    } catch {
      // External MCP permission sync is best-effort.
    }
  }
}

function setSendKeysEnabled(enabled) {
  const next = enabled === true;
  if (next === sendKeysEnabled) return;
  sendKeysEnabled = next;
  try {
    if (typeof externalMcpActivityHook?.onSendKeysEnabledChanged === "function") {
      externalMcpActivityHook.onSendKeysEnabledChanged();
    }
  } catch {
    // External MCP tool-list sync is best-effort; dispatch enforces the value.
  }
}

function getSendKeysEnabled() {
  return sendKeysEnabled;
}

function setExternalMcpHooks(hooks = null) {
  externalMcpActivityHook = hooks && typeof hooks === "object" ? hooks : null;
  externalMcpHostReadyHook = typeof hooks?.onBridgeHostReady === "function"
    ? hooks.onBridgeHostReady.bind(hooks)
    : null;
}

function notifyExternalMcpActivity(method, params) {
  try {
    const chatSessionId = params?.chatSessionId || null;
    if (chatSessionId === EXTERNAL_MCP_CHAT_SESSION_ID) {
      externalMcpActivityHook?.recordActivity?.({ method, chatSessionId });
    }
  } catch {
    // Ignore activity hook failures.
  }
}

/**
 * Build MCP session metadata from the live main-process session map and
 * register it under the reserved external MCP chat scope.
 */
function syncLiveSessionsToExternalScope(chatSessionId = EXTERNAL_MCP_CHAT_SESSION_ID) {
  const existingScoped = scopedMetadata.get(chatSessionId);
  const existingMeta = existingScoped?.metadata || new Map();
  const sessionList = [];
  if (sessions && typeof sessions.entries === "function") {
    for (const [sessionId, session] of sessions.entries()) {
      if (!session || typeof session !== "object") continue;
      if (!existingMeta.has(sessionId) && liveSessionMetadata.get(sessionId)?.externalMcpOwned !== true) continue;
      const previous = findSessionMetaAcrossScopes(sessionId) || {};
      sessionList.push({
        sessionId,
        externalMcpOwned: true,
        hostId: session.hostId || previous.hostId || "",
        savedHostId: session.savedHostId || previous.savedHostId || "",
        hostname: session.hostname || session.host || previous.hostname || "",
        label: session.label || session.hostname || previous.label || sessionId,
        os: session.os || previous.os || "",
        username: session.username || previous.username || "",
        protocol: session.protocol || session.type || previous.protocol || "",
        shellType: session.shellKind || session.shellType || previous.shellType || "",
        deviceType: session.deviceType || previous.deviceType || "",
        connected: session.connected !== false,
        hostChain: Array.isArray(session.hostChain)
          ? session.hostChain
          : (Array.isArray(previous.hostChain) ? previous.hostChain : []),
        activePortForwards: Array.isArray(session.activePortForwards)
          ? session.activePortForwards
          : (Array.isArray(previous.activePortForwards) ? previous.activePortForwards : []),
      });
    }
  }
  // 工作进程托管的终端和重连中的标签可能不在主进程的运行时表中。
  const liveIds = new Set(sessionList.map((entry) => entry.sessionId));
  for (const sessionId of new Set([...existingMeta.keys(), ...liveSessionMetadata.keys()])) {
    if (liveIds.has(sessionId)) continue;
    if (!existingMeta.has(sessionId) && liveSessionMetadata.get(sessionId)?.externalMcpOwned !== true) continue;
    const meta = findSessionMetaAcrossScopes(sessionId);
    if (meta) sessionList.push({ sessionId, ...meta, externalMcpOwned: true });
  }
  if (sessionList.length) updateSessionMetadata(sessionList, chatSessionId);
  return { ok: true, count: sessionList.length, chatSessionId };
}

function findSessionMetaAcrossScopes(sessionId, excludeChatSessionId = null) {
  let latest = liveSessionMetadata.get(sessionId) || null;
  let latestRevision = Number.isSafeInteger(latest?._revision) ? latest._revision : -1;
  for (const [scopeId, scoped] of scopedMetadata.entries()) {
    if (excludeChatSessionId && scopeId === excludeChatSessionId) continue;
    const meta = scoped?.metadata?.get?.(sessionId);
    if (!meta) continue;
    const revision = Number.isSafeInteger(meta._revision) ? meta._revision : 0;
    if (revision > latestRevision) {
      latest = meta;
      latestRevision = revision;
    }
  }
  return latest;
}

/**
 * App-owned live session snapshot. Unlike the External MCP scope, this is
 * always refreshed by the main renderer and is never exposed as a scope of
 * its own. It only supplies current state for session ids a chat already owns.
 */
function updateLiveSessionMetadata(sessionList) {
  const incoming = Array.isArray(sessionList) ? sessionList : [];
  const updateRevision = ++sessionMetadataRevision;
  const next = new Map();
  for (const entry of incoming) {
    if (!entry || typeof entry !== "object" || !entry.sessionId) continue;
    if (entry.connected === true) sessionService?.forgetReconnect(entry.sessionId);
    next.set(entry.sessionId, {
      ...(entry.externalMcpOwned === true ? { externalMcpOwned: true } : {}),
      hostname: entry.hostname || "",
      label: entry.label || "",
      os: entry.os || "",
      username: entry.username || "",
      protocol: entry.protocol || "",
      shellType: entry.shellType || "",
      deviceType: entry.deviceType || "",
      connected: entry.connected !== false,
      hostId: entry.hostId || "",
      savedHostId: entry.savedHostId || "",
      hostChain: Array.isArray(entry.hostChain) ? entry.hostChain : [],
      activePortForwards: Array.isArray(entry.activePortForwards) ? entry.activePortForwards : [],
      _revision: updateRevision,
    });
  }
  liveSessionMetadata = next;
  return { ok: true, count: next.size };
}

function getPermissionMode() {
  return permissionMode;
}

function setChatSessionCancelled(chatSessionId, cancelled) {
  if (!chatSessionId) return;
  if (cancelled) {
    cancelledChatSessions.add(chatSessionId);
  } else {
    cancelledChatSessions.delete(chatSessionId);
  }
}

function isChatSessionCancelled(chatSessionId) {
  return Boolean(chatSessionId && cancelledChatSessions.has(chatSessionId));
}

function getActiveChatExecution(chatSessionId) {
  if (!chatSessionId) return null;
  return activeExecChatSessions.get(chatSessionId) || null;
}

function beginChatExecution(chatSessionId, sessionId, command) {
  if (!chatSessionId) return { ok: true, release: () => {} };
  const active = getActiveChatExecution(chatSessionId);
  if (active) {
    return {
      ok: false,
      active,
    };
  }
  activeExecChatSessions.set(chatSessionId, {
    sessionId,
    command,
    startedAt: Date.now(),
  });
  let released = false;
  return {
    ok: true,
    release: () => {
      if (released) return;
      released = true;
      const current = activeExecChatSessions.get(chatSessionId);
      if (current && current.sessionId === sessionId && current.command === command) {
        activeExecChatSessions.delete(chatSessionId);
      }
    },
  };
}

/**
 * Register metadata for terminal sessions (called from renderer via IPC).
 * Metadata is stored per-scope (chatSessionId) so different AI chat sessions
 * only see their own hosts.
 * @param {Array<{sessionId, hostname, label, os, username, connected, protocol?, shellType?}>} sessionList
 * @param {string} [chatSessionId] - AI chat session ID for per-scope isolation
 */
function updateSessionMetadata(sessionList, chatSessionId) {
  const list = Array.isArray(sessionList) ? sessionList : [];
  const incoming = chatSessionId === EXTERNAL_MCP_CHAT_SESSION_ID
    ? list.filter((entry) => entry?.sessionId && (entry.externalMcpOwned === true
      || openedSessionOwnership.validate(chatSessionId, entry.sessionId).ok))
    : list;
  const updateRevision = ++sessionMetadataRevision;
  // Authoritative empty replace: clear retention ownership for this scope so a
  // later non-empty sync cannot resurrect sessions via cross-scope fallback.
  if (chatSessionId && chatSessionId !== EXTERNAL_MCP_CHAT_SESSION_ID && incoming.length === 0) {
    openedSessionOwnership.releaseScopeOwnership(chatSessionId);
  }
  // host_open merges the new session into this chat scope, but the AI side
  // panel later pushes a full replace of only the currently focused tab —
  // which would drop mid-turn opened sessions. Retain ownership-tracked ids.
  const effectiveList = chatSessionId
    ? retainOwnedSessions({
      incomingSessions: incoming,
      ownedSessionIds: openedSessionOwnership.listOwned(chatSessionId),
      previousById: scopedMetadata.get(chatSessionId)?.metadata || null,
      // Skip the current scope so a stale connected:false snapshot cannot
      // shadow a fresher copy from External MCP / another chat tab.
      findFallbackMeta: (sessionId) => findSessionMetaAcrossScopes(sessionId, chatSessionId),
    })
    : incoming;
  debugLog("updateSessionMetadata", {
    chatSessionId,
    count: effectiveList.length,
    sessionIds: effectiveList.map(s => s.sessionId),
  });
  const ids = effectiveList.map(s => s.sessionId);
  const metaMap = new Map();
  for (const s of effectiveList) {
    metaMap.set(s.sessionId, {
      ...(chatSessionId === EXTERNAL_MCP_CHAT_SESSION_ID ? { externalMcpOwned: true } : {}),
      hostname: s.hostname || "",
      label: s.label || "",
      os: s.os || "",
      username: s.username || "",
      protocol: s.protocol || "",
      shellType: s.shellType || "",
      deviceType: s.deviceType || "",
      connected: s.connected !== false,
      hostId: s.hostId || "",
      savedHostId: s.savedHostId || "",
      hostChain: Array.isArray(s.hostChain) ? s.hostChain : [],
      activePortForwards: Array.isArray(s.activePortForwards) ? s.activePortForwards : [],
      _revision: Number.isSafeInteger(s._revision) ? s._revision : updateRevision,
    });
  }

  // Store per-scope metadata when chatSessionId is provided
  if (chatSessionId) {
    scopedMetadata.set(chatSessionId, { sessionIds: ids, metadata: metaMap });
  }
}

/**
 * Merge session metadata into an existing chat scope without dropping
 * previously known sessions. Used for the app-wide External MCP scope so a
 * single Catty sidebar push cannot shrink the exposed host set.
 */
function mergeSessionMetadata(sessionList, chatSessionId) {
  if (!chatSessionId || !Array.isArray(sessionList)) return { ok: false, count: 0 };
  const existing = scopedMetadata.get(chatSessionId);
  const byId = new Map();
  if (existing?.metadata) {
    for (const [sessionId, meta] of existing.metadata.entries()) {
      byId.set(sessionId, { sessionId, ...meta });
    }
  }
  for (const entry of sessionList) {
    if (!entry || typeof entry !== "object" || !entry.sessionId) continue;
    const previous = byId.get(entry.sessionId) || {};
    byId.set(entry.sessionId, {
      sessionId: entry.sessionId,
      ...(entry.externalMcpOwned === true || previous.externalMcpOwned === true ? { externalMcpOwned: true } : {}),
      hostname: entry.hostname || previous.hostname || "",
      label: entry.label || previous.label || "",
      os: entry.os || previous.os || "",
      username: entry.username || previous.username || "",
      protocol: entry.protocol || previous.protocol || "",
      shellType: entry.shellType || previous.shellType || "",
      deviceType: entry.deviceType || previous.deviceType || "",
      connected: entry.connected !== undefined ? entry.connected !== false : previous.connected !== false,
      hostId: entry.hostId || previous.hostId || "",
      savedHostId: Object.prototype.hasOwnProperty.call(entry, "savedHostId")
        ? entry.savedHostId || ""
        : previous.savedHostId || "",
      hostChain: Array.isArray(entry.hostChain)
        ? entry.hostChain
        : (Array.isArray(previous.hostChain) ? previous.hostChain : []),
      activePortForwards: Array.isArray(entry.activePortForwards)
        ? entry.activePortForwards
        : (Array.isArray(previous.activePortForwards) ? previous.activePortForwards : []),
    });
  }
  updateSessionMetadata(Array.from(byId.values()), chatSessionId);
  return { ok: true, count: byId.size };
}

function normalizeAttachmentEntry(attachment) {
  if (!attachment || typeof attachment !== "object") return null;
  const filename = String(attachment.filename || "attachment").trim() || "attachment";
  const mediaType = String(attachment.mediaType || "application/octet-stream").trim() || "application/octet-stream";
  const base64Data = typeof attachment.base64Data === "string" ? attachment.base64Data : "";
  const filePathValue = typeof attachment.filePath === "string" ? attachment.filePath.trim() : "";
  if (!base64Data && !filePathValue) return null;
  let resolvedPath = filePathValue;
  if (filePathValue) {
    try {
      resolvedPath = path.resolve(filePathValue);
    } catch {
      resolvedPath = filePathValue;
    }
  }
  const sizeBytes = base64Data ? Buffer.byteLength(base64Data, "base64") : undefined;
  return {
    filename,
    mediaType,
    filePath: resolvedPath,
    base64Data,
    sizeBytes,
  };
}

function updateAttachmentMetadata(attachments, chatSessionId) {
  if (!chatSessionId || !Array.isArray(attachments)) return;
  const existing = scopedAttachments.get(chatSessionId) || new Map();
  for (const attachment of attachments) {
    const normalized = normalizeAttachmentEntry(attachment);
    if (!normalized) continue;
    const key = normalized.filePath || normalized.filename;
    existing.set(key, normalized);
  }
  scopedAttachments.set(chatSessionId, existing);
}

function getScopedAttachments(chatSessionId) {
  if (!chatSessionId) return [];
  return Array.from(scopedAttachments.get(chatSessionId)?.values() || []);
}

function attachmentSummary(attachment) {
  return {
    filename: attachment.filename,
    mediaType: attachment.mediaType,
    filePath: attachment.filePath || undefined,
    sizeBytes: attachment.sizeBytes,
  };
}

function handleListAttachments(params) {
  const chatSessionId = params?.chatSessionId;
  if (!chatSessionId || typeof chatSessionId !== "string") {
    return { ok: false, error: "chatSessionId is required." };
  }
  return {
    ok: true,
    attachments: getScopedAttachments(chatSessionId).map(attachmentSummary),
  };
}

const TEXT_ATTACHMENT_EXTENSIONS = new Set([
  ".txt", ".md", ".markdown", ".json", ".jsonc", ".jsonl", ".yaml", ".yml",
  ".toml", ".ini", ".csv", ".tsv", ".xml", ".html", ".css", ".js", ".jsx",
  ".ts", ".tsx", ".mjs", ".cjs", ".py", ".sh", ".bash", ".zsh", ".fish",
  ".rs", ".go", ".java", ".kt", ".rb", ".php", ".sql", ".log", ".conf",
  ".cfg", ".env", ".gitignore",
]);

function isLikelyTextAttachment(mediaType, filename) {
  return /^text\//i.test(mediaType)
    || /^(application\/(json|xml|javascript|x-javascript|typescript|yaml|x-yaml|toml|csv|x-ndjson|ndjson))$/i.test(mediaType)
    || /\+(json|xml)$/i.test(mediaType)
    || TEXT_ATTACHMENT_EXTENSIONS.has(path.extname(filename || "").toLowerCase());
}

function findRegisteredAttachment(params) {
  const chatSessionId = params?.chatSessionId;
  if (!chatSessionId || typeof chatSessionId !== "string") {
    return { error: "chatSessionId is required." };
  }
  const attachments = getScopedAttachments(chatSessionId);
  const requestedPath = typeof params.filePath === "string" && params.filePath.trim()
    ? path.resolve(params.filePath.trim())
    : "";
  const requestedName = typeof params.filename === "string" ? params.filename.trim() : "";
  if (!requestedPath && !requestedName) {
    return { error: "filePath or filename is required." };
  }
  const attachment = attachments.find((entry) => (
    (requestedPath && entry.filePath === requestedPath)
    || (requestedName && entry.filename === requestedName)
  ));
  if (!attachment) {
    return { error: "Attachment is not registered for this chat session." };
  }
  return { attachment };
}

function handleReadAttachment(params) {
  const found = findRegisteredAttachment(params);
  if (found.error) return { ok: false, error: found.error };
  const attachment = found.attachment;
  const maxBytes = Number.isSafeInteger(params?.maxBytes) && params.maxBytes >= 0
    ? params.maxBytes
    : null;
  let base64Data = attachment.base64Data;
  if (maxBytes !== null && base64Data && Buffer.byteLength(base64Data, "base64") > maxBytes) {
    return { ok: false, error: "Attachment exceeds the requested size limit." };
  }
  if (!base64Data && attachment.filePath) {
    try {
      if (maxBytes === null) {
        base64Data = fs.readFileSync(attachment.filePath).toString("base64");
      } else {
        const fd = fs.openSync(attachment.filePath, "r");
        try {
          const chunk = Buffer.alloc(Math.min(64 * 1024, maxBytes + 1));
          const chunks = [];
          let total = 0;
          while (total <= maxBytes) {
            const read = fs.readSync(fd, chunk, 0, Math.min(chunk.length, maxBytes + 1 - total), null);
            if (read === 0) break;
            chunks.push(Buffer.from(chunk.subarray(0, read)));
            total += read;
          }
          if (total > maxBytes) return { ok: false, error: "Attachment exceeds the requested size limit." };
          base64Data = Buffer.concat(chunks, total).toString("base64");
        } finally {
          fs.closeSync(fd);
        }
      }
    } catch (err) {
      return { ok: false, error: err?.message || "Failed to read attachment." };
    }
  }
  if (!base64Data && !attachment.filePath) return { ok: false, error: "Attachment content is unavailable." };
  const buffer = Buffer.from(base64Data, "base64");
  if (maxBytes !== null && buffer.length > maxBytes) {
    return { ok: false, error: "Attachment exceeds the requested size limit." };
  }
  const result = {
    ok: true,
    filename: attachment.filename,
    mediaType: attachment.mediaType,
    filePath: attachment.filePath || undefined,
    sizeBytes: buffer.length,
    base64Data,
  };
  if (isLikelyTextAttachment(attachment.mediaType, attachment.filename)) {
    result.text = buffer.toString("utf8");
  }
  return result;
}

/**
 * Get scoped session IDs for a specific chat session.
 */
function getScopedSessionIds(chatSessionId) {
  if (!chatSessionId) return [];
  const scoped = scopedMetadata.get(chatSessionId);
  return scoped?.sessionIds || [];
}

/**
 * Resolve the effective session scope for a request.
 * Explicit per-call scopedSessionIds may only narrow the chat scope, never widen it.
 *
 * Returns:
 * - `null` when no scope context was provided at all
 * - `[]` when the effective scope is intentionally empty
 * - a concrete array of allowed session IDs otherwise
 */
function resolveScopedSessionIds(chatSessionId, explicitScopedIds = null) {
  const hasExplicitScope = Array.isArray(explicitScopedIds);
  const hasChatScope = typeof chatSessionId === "string" && chatSessionId.length > 0;

  if (!hasExplicitScope && !hasChatScope) {
    return null;
  }

  if (!hasChatScope) {
    return explicitScopedIds;
  }

  const chatScopedIds = getScopedSessionIds(chatSessionId);
  if (!hasExplicitScope) {
    return chatScopedIds;
  }

  const chatScopedSet = new Set(chatScopedIds);
  return explicitScopedIds.filter((sessionId) => chatScopedSet.has(sessionId));
}

/**
 * Look up metadata for a sessionId, scoped to a specific chat session.
 * Falls back to session object properties if no scoped metadata is found.
 * When this scope still has a stale connected:false snapshot (common after
 * host_open + tab switch), refresh connected from a fresher cross-scope copy.
 * Owned host_open sessions also refresh while still connected so another
 * scope's empty activePortForwards reaches getContext without a later sidebar
 * replace.
 */
function getSessionMeta(sessionId, chatSessionId) {
  if (!chatSessionId) return null;
  const scoped = scopedMetadata.get(chatSessionId);
  const meta = scoped?.metadata?.get(sessionId) || null;
  if (!meta) return null;
  const owned = openedSessionOwnership.validate(chatSessionId, sessionId).ok;
  // Live non-owned snapshots stay local. Owned sessions (and stale
  // connected:false copies) consult other scopes.
  if (!owned && meta.connected !== false) return toPublicSessionMeta(meta);
  const fresher = findSessionMetaAcrossScopes(sessionId, chatSessionId);
  if (!fresher) return toPublicSessionMeta(meta);
  if (!owned && fresher.connected === false) return toPublicSessionMeta(meta);
  const refreshed = mergeRetentionMeta(meta, fresher);
  if (!refreshed) return toPublicSessionMeta(meta);
  scoped.metadata.set(sessionId, refreshed);
  return toPublicSessionMeta(refreshed);
}

function toPublicSessionMeta(meta) {
  if (!meta || typeof meta !== "object") return meta;
  const { _revision, ...publicMeta } = meta;
  return publicMeta;
}

function getApprovalTarget(params) {
  if (typeof params?.sessionId !== 'string' || !params.sessionId) return null;
  const meta = getSessionMeta(params.sessionId, params.chatSessionId);
  if (!meta) return null;
  return {
    sessionId: params.sessionId,
    hostId: meta.savedHostId || '',
    label: meta.label || meta.hostname || params.sessionId,
    hostname: meta.hostname || '',
  };
}

function buildOpenedSessionMeta(result, sessionId) {
  const host = result?.host && typeof result.host === "object" ? result.host : {};
  return {
    sessionId,
    hostname: host.hostname || "",
    label: host.label || host.hostname || sessionId,
    os: host.os || "",
    username: host.username || "",
    protocol: result?.protocol || host.protocol || "",
    shellType: "",
    deviceType: host.deviceType || "",
    connected: result?.status === "connected",
    hostId: result?.hostId || host.id || "",
    savedHostId: result?.savedHostId && result.savedHostId === (result?.hostId || host.id)
      ? result.savedHostId
      : "",
    hostChain: [],
    activePortForwards: [],
  };
}

function ensureOpenedSessionMetadata(chatSessionId, sessionId, result) {
  if (!chatSessionId || !sessionId) return;
  if (scopedMetadata.get(chatSessionId)?.metadata?.has(sessionId)) return;
  const latest = findSessionMetaAcrossScopes(sessionId, chatSessionId);
  mergeSessionMetadata([{
    ...(latest ? { sessionId, ...latest } : buildOpenedSessionMeta(result, sessionId)),
    ...(chatSessionId === EXTERNAL_MCP_CHAT_SESSION_ID ? { externalMcpOwned: true } : {}),
  }], chatSessionId);
}

/**
 * Drop host_open ownership and scoped metadata after a terminal session is
 * actually closed (explicit UI tab close or agent session_close).
 */
function forgetClosedTerminalSession(sessionId) {
  if (!sessionId) return;
  sessionService?.forgetReconnect(sessionId);
  sessionService?.forgetRecovery(sessionId);
  terminalSessionCloseRevision += 1;
  closedTerminalSessionRevisions.delete(sessionId);
  closedTerminalSessionRevisions.set(sessionId, terminalSessionCloseRevision);
  while (closedTerminalSessionRevisions.size > MAX_CLOSED_TERMINAL_SESSION_REVISIONS) {
    closedTerminalSessionRevisions.delete(closedTerminalSessionRevisions.keys().next().value);
  }
  sessionIdleManager.forgetSession(sessionId);
  openedSessionOwnership.forgetSession(sessionId);
  liveSessionMetadata.delete(sessionId);
  for (const scoped of scopedMetadata.values()) {
    scoped.sessionIds = scoped.sessionIds.filter((id) => id !== sessionId);
    scoped.metadata.delete(sessionId);
  }
}

function forgetUnownedTerminalSessionMetadata(sessionId) {
  if (!sessionId) return;
  openedSessionOwnership.forgetSession(sessionId);
  liveSessionMetadata.delete(sessionId);
  for (const scoped of scopedMetadata.values()) {
    scoped.sessionIds = scoped.sessionIds.filter((id) => id !== sessionId);
    scoped.metadata.delete(sessionId);
  }
}

/**
 * Run an array of async task factories with a concurrency limit.
 */
/**
 * Shell-aware blocklist check. `shellKind` selects the default pattern groups;
 * settings entries that are not default patterns always apply. Unknown kinds
 * keep the strict full default table.
 */
function checkCommandSafetyForShell(command, shellKind) {
  return checkBlocklistForShell(command, shellKind, commandBlocklist);
}

/**
 * Settings additions plus shell-independent (common) defaults. For
 * metadata-only call sites with no live session: the terminal worker re-runs
 * the shell-selected defaults on the live session before execution.
 */
function checkCommandSafetyCommonOnly(command) {
  return checkBlocklistCommonOnly(command, commandBlocklist);
}

// ── TCP Server ──

function getOrCreateHost() {
  if (tcpServer && tcpPort) {
    // Host is alive; repair the discovery file if it was removed out-of-band.
    ensureCliDiscoveryFile();
    return Promise.resolve(tcpPort);
  }
  if (pendingHostStart?.promise) return pendingHostStart.promise;

  // Generate a random auth token for this server instance
  authToken = crypto.randomBytes(32).toString("hex");

  const server = net.createServer((socket) => {
    debugLog("TCP client connected");
    handleConnection(socket);
  });
  const startState = {
    promise: null,
    server,
    cancel: null,
  };

  const startPromise = new Promise((resolve, reject) => {
    let settled = false;
    const finishReject = (err) => {
      if (settled) return;
      settled = true;
      if (pendingHostStart === startState) {
        pendingHostStart = null;
      }
      if (tcpServer !== server) {
        authToken = null;
      }
      reject(err);
    };
    const finishResolve = (value) => {
      if (settled) return;
      settled = true;
      if (pendingHostStart === startState) {
        pendingHostStart = null;
      }
      resolve(value);
    };
    startState.cancel = () => {
      try {
        server.close();
      } catch {
        // Ignore close failures while aborting a host startup.
      }
      finishReject(new Error("TCP bridge startup cancelled"));
    };

    server.listen(0, "127.0.0.1", () => {
      if (settled) {
        try {
          server.close();
        } catch {
          // Ignore close failures for a host that was already cancelled.
        }
        return;
      }
      tcpPort = server.address().port;
      tcpServer = server;
      debugLog("TCP server listening", { port: tcpPort });
      writeCliDiscoveryFile();
      startDiscoverySelfHeal();
      try {
        externalMcpHostReadyHook?.({ port: tcpPort, token: authToken });
      } catch {
        // External MCP host-ready sync is best-effort.
      }
      finishResolve(tcpPort);
    });

    server.on("error", (err) => {
      console.error("[MCP Bridge] TCP server error:", err.message);
      finishReject(err);
    });
  });

  startState.promise = startPromise;
  pendingHostStart = startState;
  return startPromise;
}

const MAX_TCP_BUFFER = 10 * 1024 * 1024; // 10MB

function handleConnection(socket) {
  let buffer = "";
  socket.setEncoding("utf-8");

  socket.on("data", (chunk) => {
    if (buffer.length + chunk.length > MAX_TCP_BUFFER) {
      console.error("[MCP Bridge] TCP buffer exceeded max size, dropping connection");
      socket.destroy();
      return;
    }
    const previousBufferLength = buffer.length;
    buffer += chunk;
    let consumedUntil = 0;
    let searchFrom = previousBufferLength;
    let newlineIdx;
    while ((newlineIdx = buffer.indexOf("\n", searchFrom)) !== -1) {
      const line = buffer.slice(consumedUntil, newlineIdx);
      consumedUntil = newlineIdx + 1;
      searchFrom = consumedUntil;
      if (!line.trim()) continue;
      debugLog("Incoming message", { bytes: Buffer.byteLength(line) });
      handleMessage(socket, line);
    }
    if (consumedUntil > 0) buffer = buffer.slice(consumedUntil);
  });

  socket.on("error", () => {
    // Client disconnected — nothing to do
  });
}

async function handleMessage(socket, line) {
  let msg;
  try {
    msg = JSON.parse(line);
  } catch {
    return;
  }

  const { id, method, params } = msg;
  debugLog("handleMessage", { id, method });
  if (id == null || !method) return;

  // ── Authentication gate ──
  // The first message from any connection MUST be auth/verify with the correct token.
  // All other methods are rejected until the socket is authenticated.
  if (!authenticatedSockets.has(socket)) {
    const presentedToken = typeof params?.token === "string" ? params.token : "";
    const isCattyToken = Boolean(presentedToken && authToken && presentedToken === authToken);
    const isExternalToken = Boolean(
      presentedToken && externalAuthToken && presentedToken === externalAuthToken,
    );
    const isDelegatedToken = method === "auth/verify" && pluginAgentDelegations.authenticate(presentedToken, socket);
    if (method === "auth/verify" && (isCattyToken || isExternalToken || isDelegatedToken)) {
      if (isExternalToken && !externalMcpActivityHook?.isEnabled?.()) {
        const response = JSON.stringify({
          jsonrpc: "2.0",
          id,
          error: {
            code: -32001,
            message: "External MCP is disabled. Re-enable it in Netcatty Settings → AI.",
          },
        }) + "\n";
        if (!socket.destroyed) {
          socket.write(response);
          socket.destroy();
        }
        return;
      }
      debugLog("auth/verify success", { external: isExternalToken });
      authenticatedSockets.add(socket);
      if (isExternalToken) {
        markExternalMcpSocket(socket);
      }
      const response = JSON.stringify({ jsonrpc: "2.0", id, result: { ok: true } }) + "\n";
      if (!socket.destroyed) socket.write(response);
      return;
    }
    console.warn("[MCP Bridge] auth/verify failed or unexpected first method", method);
    // Wrong token or wrong method — reject and close
    const response = JSON.stringify({
      jsonrpc: "2.0",
      id,
      error: { code: -32001, message: "Authentication required. Send auth/verify with valid token first." },
    }) + "\n";
    if (!socket.destroyed) {
      socket.write(response);
      socket.destroy();
    }
    return;
  }

  try {
    const callParams = { ...(params || {}) };
    const delegatedChat = pluginAgentDelegations.boundChat(socket);
    if (delegatedChat) {
      if (callParams.chatSessionId && callParams.chatSessionId !== delegatedChat) throw Error("Agent connection cannot change its session");
      callParams.chatSessionId = delegatedChat;
    } else if (pluginAgentDelegations.isReserved(callParams.chatSessionId)) {
      throw Error("Delegated Agent credentials required");
    }
    // External-token sockets always operate under the reserved app-wide scope so
    // callers cannot omit chatSessionId and widen access via scopedSessionIds.
    if (externalMcpSockets.has(socket)) {
      callParams.chatSessionId = EXTERNAL_MCP_CHAT_SESSION_ID;
    }
    const isExternalScope = callParams.chatSessionId === EXTERNAL_MCP_CHAT_SESSION_ID;
    if (isExternalScope) {
      markExternalMcpSocket(socket);
    }
    // External MCP clients keep an authenticated TCP socket after disable unless
    // we reject reserved-scope RPCs (and previously marked external sockets).
    if (
      (isExternalScope || externalMcpSockets.has(socket))
      && !externalMcpActivityHook?.isEnabled?.()
    ) {
      throw new Error(
        "External MCP is disabled. Re-enable it in Netcatty Settings → AI.",
      );
    }
    notifyExternalMcpActivity(method, callParams);
    const aiPrivacyService = getAiPrivacyService();
    let result;
    if (isExternalScope || externalMcpSockets.has(socket)) {
      result = await dispatch(method, callParams, {
        externalSocket: socket,
        beforeExecute: aiPrivacyService.createPolicyGuard(),
      });
    } else {
      const boundScope = managedPrivacyScopes.get(socket);
      if (boundScope && boundScope !== callParams.chatSessionId) {
        throw new Error("Managed agent connection cannot change its chat session.");
      }
      if (aiPrivacyService.isEnabled() && callParams.chatSessionId) {
        managedPrivacyScopes.set(socket, callParams.chatSessionId);
      }
      result = await createManagedPrivacyBoundary(
        (rpcMethod, rpcParams, context) => dispatch(rpcMethod, rpcParams, { ...context, externalSocket: socket }),
        aiPrivacyService,
      )(method, callParams);
    }
    const response = JSON.stringify({ jsonrpc: "2.0", id, result }) + "\n";
    if (!socket.destroyed) socket.write(response);
  } catch (err) {
    const response = JSON.stringify({
      jsonrpc: "2.0",
      id,
      error: { code: -32000, message: err?.message || String(err) },
    }) + "\n";
    if (!socket.destroyed) socket.write(response);
  }
}

// ── RPC Dispatch ──

let _capabilitiesPolicy = null;
const getCapabilitiesPolicy = () => (_capabilitiesPolicy ??= require("../capabilities/policy.cjs"));
const evaluateRpcPermission = (...args) => getCapabilitiesPolicy().evaluateRpcPermission(...args);
const evaluatePermissionWithGrants = (...args) => getCapabilitiesPolicy().evaluatePermissionWithGrants(...args);
let _capabilitiesConstants = null;
const getCapabilitySurfaces = () => (_capabilitiesConstants ??= require("../capabilities/constants.cjs")).CAPABILITY_SURFACES;
const getCapabilityByRpcMethod = (...args) => require("../capabilities/registry.cjs").getCapabilityByRpcMethod(...args);
const listMcpTools = (...args) => require("../capabilities/codegen/toolSurfaces.cjs").listMcpTools(...args);
let _capabilityRpcDispatchMod = null;
const getCapabilityRpcDispatchMod = () => (_capabilityRpcDispatchMod ??= require("./mcpServerBridge/capabilityRpcDispatch.cjs"));
const buildBuiltinRpcHandlerRegistry = (...args) =>
  require("./mcpServerBridge/builtinRpcHandlers.cjs").buildBuiltinRpcHandlerRegistry(...args);

let invokeVaultAgentFn = null;

function setVaultAgentInvoker(fn) {
  invokeVaultAgentFn = typeof fn === "function" ? fn : null;
}

let sessionService = null;
const sessionIdleManager = createSessionIdleManager({
  onIdle: async ({ chatSessionId, sessionId }, activityVersion) => {
    const hasWorkerJob = await hasActiveWorkerJobForTerminalSession(sessionId);
    if (!sessionIdleManager.isIdleCheckCurrent(sessionId, activityVersion)) {
      return;
    }
    if (activeSessionExecutions.has(sessionId) || hasWorkerJob) {
      sessionIdleManager.resume(sessionId);
      return;
    }
    if (!sessionIdleManager.beginIdleClose(sessionId, activityVersion)) {
      return;
    }
    await getSessionService().closeTracked({ chatSessionId, sessionId });
  },
});

function reportOpenedSessionActivity(event = {}) {
  const sessionId = event?.sessionId;
  if (!sessionId) return false;
  if (event.phase === "closed") {
    forgetClosedTerminalSession(sessionId);
    return true;
  }
  if (event.phase === "begin") {
    return sessionIdleManager.beginActivity(null, sessionId);
  }
  if (event.phase === "end") {
    return sessionIdleManager.endActivity(null, sessionId);
  }
  return sessionIdleManager.touch(null, sessionId);
}

// In the default terminal worker path the SSH runtime (and its prompt
// tracking state) lives in the worker, so the main-process `sessions` map is
// empty for it. Ask the owning worker for read-only prompt readiness. A miss
// or a worker failure yields null: an unknown state must never report ready.
// The probe is bounded well below the 20s recovery budget so a live-but-
// unresponsive worker cannot hang inspectRecovery past the recovery loop's
// deadline/cancel machinery.
const WORKER_SHELL_READINESS_TIMEOUT_MS = 2000;

async function queryWorkerShellReadiness(sessionId, status) {
  if (status !== "connected" || !terminalWorkerManager?.request) return null;
  // terminalWorkerManager.request has no cancellation support, so the probe
  // cannot be aborted once posted. Race it against a timeout instead: a late
  // worker response settles into an abandoned promise (fire-and-forget) and
  // never mutates state after the timeout decision.
  let timeoutId;
  try {
    const result = await Promise.race([
      terminalWorkerManager.request("netcatty:ai:shellReadiness", { sessionId }, {}),
      new Promise((resolve) => {
        timeoutId = setTimeout(
          () => resolve(null),
          WORKER_SHELL_READINESS_TIMEOUT_MS,
        );
      }),
    ]);
    if (result?.ok !== true || result.found !== true) return null;
    return {
      trackedShell: result.trackedShell === true,
      ready: Boolean(result.freshIdlePrompt || result.visibleIdlePrompt),
      readiness: result.readiness === "busy" || result.readiness === "unknown"
        ? result.readiness
        : null,
      generation: Number.isFinite(result.generation) ? result.generation : null,
      bufferedBytes: Number.isFinite(result.bufferedBytes) ? Math.max(0, result.bufferedBytes) : 0,
      unackedBytes: Number.isFinite(result.unackedBytes) ? Math.max(0, result.unackedBytes) : 0,
      outputPaused: result.outputPaused === true,
      transferActive: result.transferActive === true,
    };
  } catch {
    return null;
  } finally {
    clearTimeout(timeoutId);
  }
}

function extractCursorBoundedContextForSeed(visible) {
  // Hibernated snapshots lack xterm's live `isWrapped` line-wrap metadata, so
  // physical rows cannot safely distinguish soft-wrapped commands from prompts.
  if (visible?.source === "snapshot") return "";
  // Prefer the renderer's logical-line-reconstructed cursor tail when provided;
  // an empty string is an explicit fail-closed refusal (e.g. wrapped head
  // evicted, mid-line cursor, or non-empty rows below cursor).
  if (typeof visible?.readinessContext === "string") {
    return visible.readinessContext;
  }
  if (typeof visible?.content !== "string") return "";
  const content = visible.content;
  if (!content.trim()) return "";
  const cursorLine = visible.cursorLine;
  const startLine = visible.startLine;
  const endLine = visible.endLine;
  if (
    !Number.isInteger(cursorLine)
    || !Number.isInteger(startLine)
    || !Number.isInteger(endLine)
  ) {
    return content;
  }
  if (cursorLine < startLine || cursorLine > endLine) {
    return "";
  }
  if (visible.cursorAtLineEnd === false) {
    return "";
  }
  const lines = content.replace(/\r\n/g, "\n").replace(/\r/g, "\n").split("\n");
  const relativeCursor = cursorLine - startLine;
  if (relativeCursor < 0 || relativeCursor >= lines.length) {
    return "";
  }
  // Only drop unused physical viewport rows below the cursor when they are
  // blank. Non-empty text below the cursor indicates a primary-screen TUI or
  // menu rather than an idle shell prompt at the cursor.
  for (let i = relativeCursor + 1; i < lines.length; i += 1) {
    if (lines[i].trim().length > 0) {
      return "";
    }
  }
  const boundedLines = lines.slice(0, relativeCursor + 1);
  return boundedLines.join("\n");
}

async function rehydrateWorkerPromptFromVisibleContext({
  sessionId,
  chatSessionId,
  scopedSessionIds,
  isCancelled,
  cancelPromise,
}) {
  const checkPreflightAbort = () => {
    if (isCancelled?.() || isChatSessionCancelled(chatSessionId)) {
      return { ok: false, error: "Cancelled", cancelled: true };
    }
    if (closingTerminalSessions.has(sessionId)) {
      return { ok: false, error: `Session "${sessionId}" is closing.`, closing: true };
    }
    const scopeErr = validateSessionScope(sessionId, chatSessionId, scopedSessionIds);
    if (scopeErr) {
      return { ok: false, error: scopeErr };
    }
    return null;
  };
  const awaitCancellable = (promise) => {
    const safePromise = Promise.resolve(promise).catch(() => null);
    return cancelPromise ? Promise.race([safePromise, cancelPromise]) : safePromise;
  };

  const initialAbort = checkPreflightAbort();
  if (initialAbort) return initialAbort;
  if (!terminalWorkerManager?.request || !invokeVaultAgentFn) {
    return { ok: true, seeded: false };
  }

  const readiness = await awaitCancellable(queryWorkerShellReadiness(sessionId, "connected"));
  const afterProbeAbort = checkPreflightAbort();
  if (afterProbeAbort) return afterProbeAbort;
  if (!readiness) return { ok: true, seeded: false };
  if (readiness.ready) return { ok: true, seeded: true };
  if (
    readiness.trackedShell !== true
    || readiness.readiness !== "unknown"
    || !Number.isFinite(readiness.generation)
    || readiness.outputPaused
  ) {
    return { ok: true, seeded: false };
  }

  // Ensure the renderer has consumed all worker output tracked up through
  // `readiness.generation` before capturing the visible buffer; otherwise a
  // newly-started command (e.g. `cat`) whose echo is still buffered or in
  // flight to the renderer could leave the old prompt on screen.
  const drainFn = drainTerminalOutputFn
    || (typeof terminalWorkerManager?.drainOutputSession === "function"
      ? require("./terminalBridge.cjs").requestTerminalOutputDrain
      : null);
  let outputDrained = false;
  if (drainFn) {
    const drainResult = await awaitCancellable(drainFn(sessionId, terminalWorkerManager));
    const afterDrainAbort = checkPreflightAbort();
    if (afterDrainAbort) return afterDrainAbort;
    if (drainResult?.success !== true) {
      return { ok: true, seeded: false };
    }
    outputDrained = true;
  } else if (readiness.bufferedBytes > 0 || readiness.unackedBytes > 0) {
    return { ok: true, seeded: false };
  }

  const visible = await awaitCancellable(handleReadContext({
    sessionId,
    chatSessionId,
    scopedSessionIds,
    range: "tail",
    maxLines: 120,
  }, { includeReadinessContext: true }));
  const afterReadAbort = checkPreflightAbort();
  if (afterReadAbort) return afterReadAbort;
  if (visible?.ok !== true || visible.alternateScreen === true) {
    return { ok: true, seeded: false };
  }
  const seedContext = extractCursorBoundedContextForSeed(visible);
  if (!seedContext.trim()) {
    return { ok: true, seeded: false };
  }

  const seeded = await awaitCancellable(terminalWorkerManager.request(
    "netcatty:ai:seedIdlePrompt",
    {
      sessionId,
      context: seedContext,
      expectedGeneration: readiness.generation,
      outputDrained,
    },
    {},
  ));
  const afterSeedAbort = checkPreflightAbort();
  if (afterSeedAbort) return afterSeedAbort;
  return { ok: true, seeded: seeded?.ok === true && seeded.ready === true };
}

async function runWorkerPromptRehydrationPreflight({
  sessionId,
  chatSessionId,
  scopedSessionIds,
}) {
  if (!chatSessionId && !Array.isArray(scopedSessionIds)) {
    return { ok: true, seeded: false };
  }
  let cancelledDuringPreflight = false;
  let resolvePreflightCancel = null;
  let preflightMarker = null;
  const cancelPromise = new Promise((resolve) => {
    resolvePreflightCancel = resolve;
  });
  if (chatSessionId) {
    preflightMarker = `__NCMCP_WORKER_PREFLIGHT_${crypto.randomBytes(8).toString("hex")}__`;
    activePtyExecs.set(preflightMarker, {
      chatSessionId,
      cancel: () => {
        cancelledDuringPreflight = true;
        resolvePreflightCancel?.(null);
      },
    });
  }
  try {
    return await rehydrateWorkerPromptFromVisibleContext({
      sessionId,
      chatSessionId,
      scopedSessionIds,
      isCancelled: () => cancelledDuringPreflight || isChatSessionCancelled(chatSessionId),
      cancelPromise,
    });
  } finally {
    if (preflightMarker) {
      activePtyExecs.delete(preflightMarker);
    }
  }
}

function getSessionService() {
  if (!sessionService) {
    const { createSessionService } = require("../capabilities/services/sessionService.cjs");
    sessionService = createSessionService({
      validateReconnect: (params = {}) => {
        const scopeErr = validateSessionScope(params.sessionId, params.chatSessionId, params.scopedSessionIds);
        if (scopeErr) return { ok: false, error: scopeErr };
        if (isChatSessionCancelled(params.chatSessionId)) return { ok: false, error: "Chat session is cancelled." };
        if (permissionMode === "observer") return { ok: false, error: "Recovery is unavailable in observer mode." };
        if (sessionIdleManager.isClosing(params.sessionId)) return { ok: false, error: "Session is closing." };
        return { ok: true };
      },
      inspectRecovery: async (params, timeoutMs) => {
        if (typeof invokeVaultAgentFn !== "function") return { ok: false, error: "Session recovery bridge is unavailable." };
        sessionIdleManager.touch(null, params.sessionId);
        const state = await invokeVaultAgentFn("session.inspectRecovery", { sessionId: params.sessionId }, { timeoutMs });
        if (state?.ok !== true) return state;
        const runtime = sessions?.get(params.sessionId);
        const meta = getSessionMeta(params.sessionId, params.chatSessionId);
        const probe = runtime ? {
          trackedShell: typeof runtime._promptTrackTail === "string",
          ready: Boolean(getFreshIdlePrompt(runtime) || getVisibleIdlePrompt(runtime)),
        } : await queryWorkerShellReadiness(params.sessionId, state.status);
        const trackedShell = Boolean(probe?.trackedShell) && !isNetworkDeviceLikeMeta(meta);
        // shellReady semantics: transport not connected → false; connected but
        // the shell is untracked or the probe missed/timed out → null (unknown);
        // a tracked shell reports its observed readiness. It is advisory for
        // callers: recovery never writes to the PTY, so an unknown or false
        // readiness only asks for an inspect_shell step, never blocks.
        const shellReady = state.status !== "connected" ? false : !probe ? null : trackedShell
          ? Boolean(probe.ready) : null;
        return { ...state, shellReady, busy: Boolean(getSessionBusyError(params.sessionId)) };
      },
      invokeSessionAgent: (...args) => {
        if (typeof invokeVaultAgentFn !== "function") {
          return Promise.resolve({ ok: false, error: "Vault agent bridge is unavailable." });
        }
        return invokeVaultAgentFn(...args);
      },
      validateClose: (params = {}) => {
        const scopeErr = validateSessionScope(
          params.sessionId,
          params.chatSessionId,
          params.scopedSessionIds,
        );
        if (scopeErr) return { ok: false, error: scopeErr };
        if (sessionIdleManager.isClosing(params.sessionId)) {
          return { ok: false, error: `Session "${params.sessionId}" is closing.` };
        }
        return openedSessionOwnership.validate(params.chatSessionId, params.sessionId);
      },
      beforeClose: async (params = {}) => {
        sessionIdleManager.beginClose(params.sessionId);
        beginTerminalSessionClose(params.sessionId);
        cancelBackgroundJobsForTerminalSession(params.sessionId);
        await cancelWorkerBackgroundJobsForTerminalSession(params.sessionId);
        await cancelSftpOpsForTerminalSession(params.sessionId);
      },
      afterClose: (params = {}, outcome = {}) => {
        endTerminalSessionClose(params.sessionId);
        if (outcome.closed) return;
        if (outcome.notFound) {
          forgetClosedTerminalSession(params.sessionId);
          return;
        }
        sessionIdleManager.resume(params.sessionId);
      },
      onClosed: async (sessionId) => {
        await settleBackgroundJobsForTerminalSession(sessionId);
        forgetClosedTerminalSession(sessionId);
      },
    });
  }
  return sessionService;
}

let _dispatchCapabilityRpc = null;
function getDispatchCapabilityRpc() {
  if (!_dispatchCapabilityRpc) {
    const { createCapabilityRpcDispatcher } = getCapabilityRpcDispatchMod();
    _dispatchCapabilityRpc = createCapabilityRpcDispatcher({
      invokeVaultAgent: (...args) => {
        if (typeof invokeVaultAgentFn !== "function") {
          return Promise.resolve({ ok: false, error: "Vault agent bridge is unavailable." });
        }
        return invokeVaultAgentFn(...args);
      },
      evaluatePermissionWithGrants,
      isDelegatedApproval: (context) => pluginAgentDelegations.isApproved(context),
      get permissionMode() {
        return permissionMode;
      },
      get permissionGrantsSnapshot() {
        return permissionGrantsSnapshot;
      },
      isChatSessionCancelled,
      requestApprovalFromRenderer,
      getApprovalTarget,
      hasSessionApproval: (socket) => Boolean(socket && sessionApprovedExternalSockets.has(socket)),
      USER_DENIED_MESSAGE: getCapabilitiesPolicy().USER_DENIED_MESSAGE,
      listPortForwards: () => listActivePortForwards(),
      sessionService: getSessionService(),
  captureHostOpenScope: (chatSessionId) => ({
    ownershipGeneration: openedSessionOwnership.captureGeneration(chatSessionId),
    closeRevision: terminalSessionCloseRevision,
  }),
  onHostOpened: async (chatSessionId, sessionId, generation, result) => {
    // The renderer creates the tab before replying to host_open. If the user
    // explicitly closes it while that reply is still in flight, the eventual
    // result must not revive ownership or scope metadata for the closed tab.
    if ((closedTerminalSessionRevisions.get(sessionId) || 0) > generation?.closeRevision) return false;
    // Reuse adds visibility only: never grant ownership or change the original
    // owner's idle lifecycle merely because another chat referenced the tab.
    if (result?.reused === true) {
      if (chatSessionId === EXTERNAL_MCP_CHAT_SESSION_ID
        && !getScopedSessionIds(chatSessionId).includes(sessionId)
        && liveSessionMetadata.get(sessionId)?.externalMcpOwned !== true) return false;
      if (generation?.ownershipGeneration?.revoked) {
        // A late renderer merge must not recreate a deleted chat's scope.
        scopedMetadata.delete(chatSessionId);
        return false;
      }
      ensureOpenedSessionMetadata(chatSessionId, sessionId, result);
      return true;
    }
    if (!openedSessionOwnership.register(
      chatSessionId,
      sessionId,
      generation?.ownershipGeneration ?? generation,
    )) {
      // The chat may have been deleted while the renderer was creating the
      // terminal. The generation revoke correctly rejects ownership, but the
      // newly created backend session must also be reclaimed or it becomes an
      // unowned session that no agent can close.
      // host_open mints a fresh tab/session id. A reconnect with that id is the
      // same logical tab and must also be reclaimed after its initiating chat
      // was deleted; unrelated sessions do not reuse the minted id.
      sessionIdleManager.track(chatSessionId, sessionId);
      await sessionService.closeTracked({ chatSessionId, sessionId });
      // A failed close stays idle-tracked so the normal bounded retry can try
      // again. Remove only scope/live metadata here so a deleted chat cannot be
      // recreated by the renderer's late merge.
      forgetUnownedTerminalSessionMetadata(sessionId);
      return false;
    }
    closedTerminalSessionRevisions.delete(sessionId);
    // A full empty scope replace can land after the renderer's best-effort
    // host_open merge but before this async operation completes. Once the open
    // succeeds, restore the returned session atomically with its ownership.
    ensureOpenedSessionMetadata(chatSessionId, sessionId, result);
    sessionIdleManager.track(chatSessionId, sessionId);
    return true;
  },
  validateScriptRunScope: async (params, vaultService) => {
    if (params?.chatSessionId !== EXTERNAL_MCP_CHAT_SESSION_ID) return null;
    const runId = typeof params?.runId === "string" ? params.runId : "";
    if (!runId) return null;
    syncLiveSessionsToExternalScope(params.chatSessionId);
    const resolvedScopedIds = resolveScopedSessionIds(params.chatSessionId, params.scopedSessionIds);
    if (!Array.isArray(resolvedScopedIds) || resolvedScopedIds.length === 0) {
      return `Script run "${runId}" is not in the current scope.`;
    }
    let owningSessionId = null;
    try {
      const scriptBridge = require("./scriptBridge.cjs");
      owningSessionId = scriptBridge.getRunSessionId?.(runId) || null;
    } catch {
      owningSessionId = null;
    }
    if (!owningSessionId && typeof vaultService?.listScriptRuns === "function") {
      try {
        const listed = await vaultService.listScriptRuns({});
        const runsList = Array.isArray(listed?.runs) ? listed.runs : [];
        const matched = runsList.find((run) => run && (run.runId === runId || run.id === runId));
        if (typeof matched?.sessionId === "string" && matched.sessionId.trim()) {
          owningSessionId = matched.sessionId.trim();
        }
      } catch {
        owningSessionId = null;
      }
    }
    if (!owningSessionId) {
      return `Script run "${runId}" is not in the current scope.`;
    }
    return validateSessionScope(owningSessionId, params.chatSessionId, params.scopedSessionIds);
  },
  filterScriptRunsByScope: (result, params) => {
    if (params?.chatSessionId !== EXTERNAL_MCP_CHAT_SESSION_ID) return result;
    if (!result || result.ok === false || !Array.isArray(result.runs)) return result;
    syncLiveSessionsToExternalScope(params.chatSessionId);
    const allowedIds = new Set(resolveScopedSessionIds(params.chatSessionId, params.scopedSessionIds) || []);
    return {
      ...result,
      runs: result.runs.filter((run) => typeof run?.sessionId === "string" && allowedIds.has(run.sessionId)),
    };
  },
    });
  }
  return _dispatchCapabilityRpc;
}
const dispatchCapabilityRpc = (...args) => getDispatchCapabilityRpc()(...args);

/**
 * Validate that a sessionId is allowed in the current scope.
 * Explicit per-call scopedSessionIds can only narrow the effective scope;
 * they are intersected with per-chatSession scoped metadata when both exist.
 *
 * An explicit empty array (`[]`) means "no access" — not "fall through to
 * global scope" — matching the documented behavior in handleGetContext.
 */
function validateSessionScope(sessionId, chatSessionId, explicitScopedIds = null) {
  if (!sessionId) return null; // will fail at handler level
  const resolvedScopedIds = resolveScopedSessionIds(chatSessionId, explicitScopedIds);
  if (resolvedScopedIds === null) {
    return "chatSessionId or scopedSessionIds is required.";
  }
  debugLog("validateSessionScope", {
    sessionId,
    chatSessionId,
    explicitScopedIds,
    resolvedScopedIds,
  });
  if (!resolvedScopedIds.includes(sessionId)) {
    return `Session "${sessionId}" is not in the current scope.`;
  }
  return null;
}

function isNetworkDeviceLikeMeta(meta) {
  const protocol = meta?.protocol || "";
  const isSshOrSerial = protocol === "ssh" || protocol === "serial";
  return (meta?.deviceType === "network" && isSshOrSerial) || protocol === "serial";
}

function buildHostFromMetadata(sessionId, meta) {
  return {
    sessionId,
    hostname: meta.hostname || "",
    label: meta.label || "",
    os: meta.os || "",
    username: meta.username || "",
    protocol: meta.protocol || "",
    shellType: meta.shellType || "",
    deviceType: meta.deviceType || "",
    connected: meta.connected !== false,
    hostId: meta.hostId || "",
    hostChain: Array.isArray(meta.hostChain) ? meta.hostChain : [],
    activePortForwards: Array.isArray(meta.activePortForwards) ? meta.activePortForwards : [],
  };
}

function pickToolHints(toolMap, hints) {
  return Object.fromEntries(
    Object.entries(hints)
      .map(([key, capabilityId]) => [key, toolMap.get(capabilityId)])
      .filter(([, toolName]) => Boolean(toolName)),
  );
}

function buildMcpToolHints() {
  const toolMap = new Map(listMcpTools().map((tool) => [tool.capabilityId, tool.mcpTool]));

  return {
    environment: toolMap.get("session.environment"),
    terminal: pickToolHints(toolMap, {
      execute: "terminal.execute",
      start: "terminal.start",
      poll: "terminal.poll",
      stop: "terminal.stop",
      // Only advertised while the Safety setting enables the tool.
      ...(sendKeysEnabled ? { sendKeys: "terminal.sendKeys" } : {}),
    }),
    attachments: pickToolHints(toolMap, {
      list: "attachment.list",
      read: "attachment.read",
    }),
    sftp: pickToolHints(toolMap, {
      list: "sftp.list",
      read: "sftp.read",
      write: "sftp.write",
      download: "sftp.download",
      upload: "sftp.upload",
    }),
  };
}

function buildTerminalToolGuidance(toolHints) {
  const terminal = toolHints?.terminal || {};
  if (terminal.execute && terminal.start && terminal.poll && terminal.stop) {
    const sendKeys = terminal.sendKeys
      ? `If a program is waiting for keyboard input (a Y/n prompt, a menu or TUI, a pager), answer it with \`${terminal.sendKeys}\`. `
      : "";
    return `For terminal commands, use \`${terminal.execute}\` for short commands and \`${terminal.start}\`, \`${terminal.poll}\`, and \`${terminal.stop}\` for long-running commands. ${sendKeys}`;
  }
  if (Object.keys(terminal).length > 0) {
    return "For terminal commands, use the terminal tools listed in tools.terminal. ";
  }
  return "";
}

/**
 * Command-safety check for a worker-owned session, run before anything is sent.
 * Shared by terminal_execute and the terminal_execute_bulk preflight so both
 * apply the same policy. Returns an error message, or null when allowed.
 */
function checkWorkerExecSafety(sessionId, command, chatSessionId) {
  const meta = getSessionMeta(sessionId, chatSessionId) || {};
  if (isNetworkDeviceLikeMeta(meta)) return null;
  // meta.shellType is not reported for remote sessions yet; until it is,
  // defer the shell-selected default patterns to the terminal worker, which
  // resolves the shell kind from the live session and idle prompt.
  const safety = meta.shellType
    ? checkCommandSafetyForShell(command, meta.shellType)
    : checkCommandSafetyCommonOnly(command);
  return safety.blocked ? `Command blocked by safety policy. Pattern: ${safety.matchedPattern}` : null;
}

/**
 * Bulk preflight for a worker-owned session. Applies the bridge-side safety check, then asks
 * the worker to run every other deterministic check (transport, shell kind, shell-aware
 * blocklist, unsupported local shell, busy background job) without sending anything.
 */
/**
 * No-send check that handleWorkerJobStart would accept this command, for
 * terminal_start_bulk. Same main-side safety check as a real worker start, then the
 * worker's job-start precheck (busy, local shell, network/serial, writable PTY,
 * shell-aware blocklist) without creating a job.
 */
async function preflightWorkerJobStart(params = {}, { probe = true } = {}) {
  const { sessionId, command, chatSessionId } = params;
  if (!terminalWorkerManager?.request) return { ok: false, error: "Session not found" };
  const blocked = checkWorkerExecSafety(sessionId, command, chatSessionId || null);
  if (blocked) return { ok: false, error: blocked };
  try {
    const result = await terminalWorkerManager.request("netcatty:ai:jobStart", {
      sessionId,
      command,
      chatSessionId: chatSessionId || null,
      commandTimeoutMs,
      sessionMeta: getSessionMeta(sessionId, chatSessionId || null) || {},
      commandBlocklist,
      precheck: true,
      // Before approval the worker must not open any channel to the host.
      ...(probe ? {} : { probe: false }),
    }, {});
    return result && result.ok === false
      ? { ok: false, error: result.error || "Session does not support background execution" }
      : { ok: true };
  } catch (err) {
    return { ok: false, error: err?.message || String(err) };
  }
}

async function preflightWorkerExec(params = {}, { probe = true } = {}) {
  const { sessionId, command, chatSessionId } = params;
  if (!terminalWorkerManager?.request) return { ok: false, error: "Session not found" };
  const blocked = checkWorkerExecSafety(sessionId, command, chatSessionId || null);
  if (blocked) return { ok: false, error: blocked };
  try {
    const result = await terminalWorkerManager.request("netcatty:ai:exec", {
      sessionId,
      command,
      chatSessionId: chatSessionId || null,
      commandTimeoutMs,
      sessionMeta: getSessionMeta(sessionId, chatSessionId || null) || {},
      enforceWallTimeout: true,
      commandBlocklist,
      precheck: true,
      // Before approval the worker must not open any channel to the host.
      ...(probe ? {} : { probe: false }),
    }, {});
    return result && result.ok === false
      ? { ok: false, error: result.error || "Session does not support command execution" }
      : { ok: true };
  } catch (err) {
    return { ok: false, error: err?.message || String(err) };
  }
}

/** Cancel only the foreground execs a chat has running inside the terminal worker. */
function cancelWorkerExecsForChat(chatSessionId) {
  if (!chatSessionId) return;
  try {
    terminalWorkerManager?.send?.("netcatty:ai:exec:cancel", { chatSessionId }, {});
  } catch {
    // The worker may already be gone.
  }
}

async function handleWorkerTerminalExec(params = {}, beforeExecute, options = {}) {
  const { sessionId, command } = params;
  if (!sessionId || !command) throw new Error("sessionId and command are required");
  if (typeof command !== "string" || !command.trim()) {
    return { ok: false, error: "Invalid command", exitCode: 1 };
  }
  if (!terminalWorkerManager?.request) {
    return { ok: false, error: "Session not found" };
  }

  const chatSessionId = params?.chatSessionId || null;
  const scopedSessionIds = params?.scopedSessionIds;
  const meta = getSessionMeta(sessionId, chatSessionId) || {};
  const metaProtocol = String(meta.protocol || "").toLowerCase();
  if (metaProtocol === "vnc" || metaProtocol === "rdp") {
    return {
      ok: false,
      error: `Remote desktop (${metaProtocol.toUpperCase()}) sessions do not support terminal command execution.`,
    };
  }
  const blockedMessage = checkWorkerExecSafety(sessionId, command, chatSessionId);
  if (blockedMessage) return { ok: false, error: blockedMessage };

  const reservation = reserveSessionExecution(sessionId, "exec");
  if (!reservation.ok) return reservation;
  const sessionToken = reservation.token;
  // terminal_execute_bulk holds the per-chat lock once for the whole fan-out.
  const executionLock = options.chatLockHeld === true
    ? { ok: true, release() {} }
    : beginChatExecution(chatSessionId, sessionId, command);
  if (!executionLock.ok) {
    releaseSessionExecution(sessionId, sessionToken);
    return {
      ok: false,
      code: "COMMAND_ALREADY_RUNNING",
      error: `Another Netcatty command is already running for chat session "${chatSessionId}". Wait for it to finish before starting a new exec.`,
      activeCommand: executionLock.active.command,
      activeSessionId: executionLock.active.sessionId,
    };
  }

  try {
    if (!isNetworkDeviceLikeMeta(meta)) {
      const preflight = await runWorkerPromptRehydrationPreflight({
        sessionId,
        chatSessionId,
        scopedSessionIds,
      });
      if (!preflight.ok) {
        return { ok: false, error: preflight.error };
      }
    }
    return await terminalWorkerManager.request("netcatty:ai:exec", {
      sessionId,
      command,
      chatSessionId,
      commandTimeoutMs,
      sessionMeta: meta,
      enforceWallTimeout: true,
      commandBlocklist,
    }, typeof beforeExecute === "function" ? { beforeExecute } : {});
  } catch (err) {
    return { ok: false, error: err?.message || String(err) };
  } finally {
    releaseSessionExecution(sessionId, sessionToken);
    executionLock.release();
  }
}

async function handleWorkerJobStart(params = {}, beforeExecute) {
  const { sessionId, command } = params;
  if (!sessionId || !command) throw new Error("sessionId and command are required");
  if (typeof command !== "string" || !command.trim()) {
    return { ok: false, error: "Invalid command", exitCode: 1 };
  }
  if (!terminalWorkerManager?.request) {
    return { ok: false, error: "Session not found" };
  }
  if (closingTerminalSessions.has(sessionId)) {
    return { ok: false, error: `Session "${sessionId}" is closing.` };
  }

  const chatSessionId = params?.chatSessionId || null;
  const scopedSessionIds = params?.scopedSessionIds;
  const meta = getSessionMeta(sessionId, chatSessionId) || {};
  const metaProtocol = String(meta.protocol || "").toLowerCase();
  if (metaProtocol === "vnc" || metaProtocol === "rdp") {
    return {
      ok: false,
      error: `Remote desktop (${metaProtocol.toUpperCase()}) sessions do not support terminal command execution.`,
    };
  }
  if (!isNetworkDeviceLikeMeta(meta)) {
    // Same shell-aware deferral as handleWorkerTerminalExec: the terminal
    // worker re-runs the shell-selected defaults on the live session.
    const safety = meta.shellType
      ? checkCommandSafetyForShell(command, meta.shellType)
      : checkCommandSafetyCommonOnly(command);
    if (safety.blocked) {
      return { ok: false, error: `Command blocked by safety policy. Pattern: ${safety.matchedPattern}` };
    }
  }

  let resolvePreflightCancel = null;
  const cancelPromise = new Promise((resolve) => {
    resolvePreflightCancel = resolve;
  });
  const pendingStart = {
    chatSessionId,
    cancelled: false,
    onCancel: () => resolvePreflightCancel?.(null),
  };
  let pendingForSession = pendingWorkerJobStarts.get(sessionId);
  if (!pendingForSession) {
    pendingForSession = new Set();
    pendingWorkerJobStarts.set(sessionId, pendingForSession);
  }
  pendingForSession.add(pendingStart);

  try {
    if (!isNetworkDeviceLikeMeta(meta)) {
      const preflight = await rehydrateWorkerPromptFromVisibleContext({
        sessionId,
        chatSessionId,
        scopedSessionIds,
        isCancelled: () => pendingStart.cancelled || isChatSessionCancelled(chatSessionId),
        cancelPromise,
      });
      if (!preflight.ok) {
        return {
          ok: false,
          error: preflight.error,
          ...(preflight.cancelled || preflight.closing ? { status: "cancelled" } : {}),
        };
      }
    }
    const result = await terminalWorkerManager.request("netcatty:ai:jobStart", {
      sessionId,
      command,
      chatSessionId,
      commandTimeoutMs,
      sessionMeta: meta,
      commandBlocklist,
    }, typeof beforeExecute === "function" ? { beforeExecute } : {});
    if (result?.ok && result.jobId) {
      if (pendingStart.cancelled || closingTerminalSessions.has(sessionId)) {
        await waitForWorkerCleanup(terminalWorkerManager.request("netcatty:ai:jobStop", {
          jobId: result.jobId,
          sessionId,
          chatSessionId,
        }, {}));
        return { ok: false, error: "Session is closing.", jobId: result.jobId, status: "cancelled" };
      }
      pruneCompletedWorkerRoutes();
      workerBackgroundJobs.set(result.jobId, {
        chatSessionId: chatSessionId || null,
        sessionId,
        completedAt: null,
      });
    }
    return result;
  } catch (err) {
    return { ok: false, error: err?.message || String(err) };
  } finally {
    pendingForSession.delete(pendingStart);
    if (pendingForSession.size === 0) pendingWorkerJobStarts.delete(sessionId);
  }
}

// Every removal from the worker route map goes through here so a later
// poll/stop miss can be explained by a matching route-removed event.
function deleteWorkerRoute(jobId, job, via) {
  // A concurrent path may already have removed (or replaced) this route; only
  // the call that really deletes it reports the removal.
  if (workerBackgroundJobs.get(jobId) !== job) return;
  emitJobDiag("route-removed", {
    jobId,
    sessionId: job?.sessionId ?? null,
    chatSessionId: job?.chatSessionId || null,
    via,
  });
  workerBackgroundJobs.delete(jobId);
}

// Retain completed worker job routes for BACKGROUND_JOB_RETENTION_MS (matching
// aiExec.cjs and backgroundJobs.cjs) so subsequent jobPoll/jobStop calls remain
// idempotent and return the terminal job state rather than "not found".
function pruneCompletedWorkerRoutes(now = Date.now()) {
  for (const [jobId, job] of workerBackgroundJobs) {
    const completedAt = Number(job?.completedAt) || 0;
    if (completedAt > 0 && now - completedAt > BACKGROUND_JOB_RETENTION_MS) {
      deleteWorkerRoute(jobId, job, "retention-expired");
    }
  }
}

// Why getWorkerJob/terminalWorkerManager could not serve a poll or stop:
// the route is gone, the caller's chat scope does not own it, or the worker
// manager is unavailable. These are different failures and must not share a label.
function describeWorkerRouteMiss(jobId) {
  if (!workerBackgroundJobs.has(jobId)) return "route-missing";
  if (!terminalWorkerManager?.request) return "worker-unavailable";
  return "scope-mismatch";
}

function getWorkerJob(jobId, chatSessionId) {
  const job = workerBackgroundJobs.get(jobId);
  if (!job) return null;
  if (job.chatSessionId && (!chatSessionId || chatSessionId !== job.chatSessionId)) {
    return null;
  }
  return job;
}

const WORKER_JOB_NOT_FOUND_ERROR = "Background job not found";

async function handleWorkerJobPoll(params = {}, beforeExecute) {
  const { jobId, chatSessionId, scopedSessionIds } = params || {};
  if (!jobId) throw new Error("jobId is required");
  pruneCompletedWorkerRoutes();
  const job = getWorkerJob(jobId, chatSessionId || null);
  if (!job || !terminalWorkerManager?.request) {
    emitJobDiag("job-stop-miss", { jobId, chatSessionId: chatSessionId || null, op: "poll", reason: describeWorkerRouteMiss(jobId) });
    return { ok: false, error: "Background job not found" };
  }
  if (job.sessionId) {
    const scopeErr = validateSessionScope(job.sessionId, chatSessionId || null, scopedSessionIds);
    if (scopeErr) return { ok: false, error: scopeErr };
  }
  const result = await terminalWorkerManager.request("netcatty:ai:jobPoll", params, typeof beforeExecute === "function" ? { beforeExecute } : {});
  if (result?.ok === false && result.error === WORKER_JOB_NOT_FOUND_ERROR) {
    // The route is still here but the worker no longer knows the job (pruned or restarted).
    emitJobDiag("job-stop-miss", { jobId, chatSessionId: chatSessionId || null, op: "poll", reason: "worker-job-missing" });
  }
  if (result?.completed && !job.completedAt) {
    job.completedAt = Date.now();
  }
  return result;
}

async function handleWorkerJobStop(params = {}, beforeExecute) {
  const { jobId, chatSessionId, scopedSessionIds } = params || {};
  if (!jobId) throw new Error("jobId is required");
  pruneCompletedWorkerRoutes();
  const job = getWorkerJob(jobId, chatSessionId || null);
  if (!job || !terminalWorkerManager?.request) {
    emitJobDiag("job-stop-miss", { jobId, chatSessionId: chatSessionId || null, op: "stop", reason: describeWorkerRouteMiss(jobId) });
    return { ok: false, error: "Background job not found" };
  }
  if (Array.isArray(scopedSessionIds) && job.sessionId && !scopedSessionIds.includes(job.sessionId)) {
    return { ok: false, error: `Session "${job.sessionId}" is not in the current scope.` };
  }
  const result = await terminalWorkerManager.request("netcatty:ai:jobStop", params, typeof beforeExecute === "function" ? { beforeExecute } : {});
  if (result?.ok === false && result.error === WORKER_JOB_NOT_FOUND_ERROR) {
    // The route is still here but the worker no longer knows the job (pruned or restarted).
    emitJobDiag("job-stop-miss", { jobId, chatSessionId: chatSessionId || null, op: "stop", reason: "worker-job-missing" });
  }
  if (result?.completed && !job.completedAt) {
    job.completedAt = Date.now();
  }
  return result;
}

async function hasActiveWorkerJobForTerminalSession(sessionId) {
  pruneCompletedWorkerRoutes();
  const matchingJobs = Array.from(workerBackgroundJobs.entries())
    .filter(([, job]) => job?.sessionId === sessionId);
  for (const [jobId, job] of matchingJobs) {
    if (job.completedAt) continue;
    if (!terminalWorkerManager?.request) return true;
    try {
      const result = await terminalWorkerManager.request("netcatty:ai:jobPoll", {
        jobId,
        sessionId,
        chatSessionId: job.chatSessionId || null,
        offset: 0,
      }, {});
      if (result?.completed || (result?.ok === false && /not found/i.test(result?.error || ""))) {
        deleteWorkerRoute(jobId, job, "stale-check");
        continue;
      }
      return true;
    } catch {
      // A transient worker failure should not close a possibly active session.
      return true;
    }
  }
  return false;
}

function cancelWorkerBackgroundJobsForSession(chatSessionId) {
  if (!chatSessionId) return;
  for (const pendingStarts of pendingWorkerJobStarts.values()) {
    for (const pendingStart of pendingStarts) {
      if (pendingStart.chatSessionId === chatSessionId) {
        pendingStart.cancelled = true;
        pendingStart.onCancel?.();
      }
    }
  }
  for (const [jobId, job] of workerBackgroundJobs) {
    if (job.chatSessionId === chatSessionId) {
      deleteWorkerRoute(jobId, job, "chat-session-cancel");
    }
  }
  // If the terminal worker has not been started, no worker-side background jobs
  // exist; avoid waking a fresh utilityProcess just to send a cancel no-op.
  if (typeof terminalWorkerManager?.isRunning === "function" && !terminalWorkerManager.isRunning()) {
    return;
  }
  try {
    terminalWorkerManager?.send?.("netcatty:ai:catty:cancel", { chatSessionId }, {});
  } catch {
    // Worker may already be gone while cancelling a torn-down chat/session.
  }
}

function waitForWorkerCleanup(requestPromise) {
  const timeoutMs = Math.max(1, Math.min(commandTimeoutMs, 5000));
  let timer = null;
  const timeoutPromise = new Promise((resolve) => {
    timer = setTimeout(resolve, timeoutMs);
  });
  return Promise.race([requestPromise, timeoutPromise]).finally(() => {
    if (timer) clearTimeout(timer);
  });
}

async function cancelWorkerBackgroundJobsForTerminalSession(sessionId) {
  if (!sessionId) return;
  for (const pendingStart of pendingWorkerJobStarts.get(sessionId) || []) {
    pendingStart.cancelled = true;
    pendingStart.onCancel?.();
  }
  const matchingJobs = [];
  const pending = [];
  for (const [jobId, job] of workerBackgroundJobs) {
    if (job.sessionId !== sessionId) continue;
    matchingJobs.push([jobId, job]);
    if (!job.completedAt && terminalWorkerManager?.request) {
      pending.push(waitForWorkerCleanup(terminalWorkerManager.request("netcatty:ai:jobStop", {
        jobId,
        sessionId,
        chatSessionId: job.chatSessionId || null,
      }, {})));
    }
  }
  if (pending.length) await Promise.allSettled(pending);
  for (const [jobId, job] of matchingJobs) deleteWorkerRoute(jobId, job, "terminal-session-cancel");
}

/** The renderer that owns a terminal session (a popup window or the main window). */
function resolveTerminalOwnerWebContents(sessionId) {
  const ownerId = terminalWorkerManager?.getSessionOwnerWebContentsId?.(sessionId)
    ?? sessions?.get(sessionId)?.webContentsId;
  const owner = ownerId == null ? undefined : electronModule?.webContents?.fromId?.(ownerId);
  if (ownerId != null && (!owner || owner.isDestroyed?.())) {
    return { ok: false, error: "Terminal window is unavailable." };
  }
  return { ok: true, webContents: owner };
}

// Read via the existing renderer bridge and the sidebar's bounded reader.
async function handleReadContext(params = {}, options = {}) {
  const scopedIds = resolveScopedSessionIds(params.chatSessionId, params.scopedSessionIds);
  const sessionId = typeof params.sessionId === "string" && params.sessionId.trim()
    ? params.sessionId.trim()
    : scopedIds?.length === 1 ? scopedIds[0] : null;
  if (!sessionId) return { ok: false, error: "sessionId is required when the scope does not contain exactly one terminal." };
  const scopeError = validateSessionScope(sessionId, params.chatSessionId, params.scopedSessionIds);
  if (scopeError) return { ok: false, error: scopeError };
  const readMeta = getSessionMeta(sessionId, params.chatSessionId) || {};
  const readProtocol = String(sessions?.get(sessionId)?.protocol || readMeta.protocol || "").toLowerCase();
  if (readProtocol === "vnc" || readProtocol === "rdp") {
    return {
      ok: false,
      error: `Remote desktop (${readProtocol.toUpperCase()}) sessions are graphical and do not support terminal_read_context. Use remote_desktop_read_screen instead.`,
    };
  }
  if (!invokeVaultAgentFn) return { ok: false, error: "Terminal context reader is unavailable." };
  const owner = resolveTerminalOwnerWebContents(sessionId);
  if (!owner.ok) return { ok: false, error: owner.error };
  const includeReadinessContext = options?.includeReadinessContext === true;
  const result = await invokeVaultAgentFn("terminal.readContext", {
    sessionId,
    range: params.range,
    startLine: params.startLine,
    maxLines: params.maxLines,
    ...(includeReadinessContext ? { includeReadinessContext: true } : {}),
  }, { webContents: owner.webContents });
  // Scope can change while the renderer drains pending terminal output.
  const currentScopeError = validateSessionScope(sessionId, params.chatSessionId, params.scopedSessionIds);
  return currentScopeError ? { ok: false, error: currentScopeError } : result;
}

function getSessionProtocol(sessionId, chatSessionId) {
  const meta = getSessionMeta(sessionId, chatSessionId) || {};
  return String(sessions?.get(sessionId)?.protocol || meta.protocol || "").toLowerCase();
}

async function handleReadRemoteScreen(params = {}) {
  const scopedIds = resolveScopedSessionIds(params.chatSessionId, params.scopedSessionIds);
  let sessionId = typeof params.sessionId === "string" && params.sessionId.trim()
    ? params.sessionId.trim()
    : null;
  if (!sessionId && Array.isArray(scopedIds) && scopedIds.length > 0) {
    const rdIds = scopedIds.filter((id) => {
      const protocol = getSessionProtocol(id, params.chatSessionId);
      return protocol === "vnc" || protocol === "rdp";
    });
    if (rdIds.length === 1) {
      sessionId = rdIds[0];
    } else if (scopedIds.length === 1) {
      sessionId = scopedIds[0];
    }
  }
  if (!sessionId) {
    return {
      ok: false,
      error: "sessionId is required when the scope does not contain exactly one remote desktop session.",
    };
  }
  const scopeError = validateSessionScope(sessionId, params.chatSessionId, params.scopedSessionIds);
  if (scopeError) return { ok: false, error: scopeError };
  const protocol = getSessionProtocol(sessionId, params.chatSessionId);
  if (protocol !== "vnc" && protocol !== "rdp") {
    return {
      ok: false,
      error: `Session "${sessionId}" is not a VNC or RDP remote desktop session. Use terminal_read_context for terminal sessions.`,
    };
  }
  if (!invokeVaultAgentFn) {
    return { ok: false, error: "Remote desktop screen reader is unavailable." };
  }
  const ownerId = terminalWorkerManager?.getSessionOwnerWebContentsId?.(sessionId)
    ?? sessions?.get(sessionId)?.webContentsId;
  const owner = ownerId == null ? undefined : electronModule?.webContents?.fromId?.(ownerId);
  if (ownerId != null && (!owner || owner.isDestroyed?.())) {
    return { ok: false, error: "Remote desktop window is unavailable." };
  }
  const result = await invokeVaultAgentFn("remoteDesktop.readScreen", {
    sessionId,
    quality: params.quality,
    cropX: params.cropX,
    cropY: params.cropY,
    cropWidth: params.cropWidth,
    cropHeight: params.cropHeight,
  }, { webContents: owner });
  // Scope can change while the renderer captures the canvas frame.
  const currentScopeError = validateSessionScope(sessionId, params.chatSessionId, params.scopedSessionIds);
  return currentScopeError ? { ok: false, error: currentScopeError } : result;
}

// ── Handler: terminal_send_keys ──

async function isSessionTransferActive(sessionId) {
  const local = sessions?.get?.(sessionId);
  if (local) return Boolean(local.ymodemActive || local.zmodemSentry?.isActive?.());
  // Worker-hosted sessions: the read-only readiness probe reports transfers.
  return (await queryWorkerShellReadiness(sessionId, "connected"))?.transferActive === true;
}

let _sendKeysHandler = null;
function getSendKeysHandler() {
  if (!_sendKeysHandler) {
    const { createSendKeysHandler } = require("./mcpServerBridge/sendKeys.cjs");
    _sendKeysHandler = createSendKeysHandler({
      isEnabled: () => sendKeysEnabled,
      validateSessionScope,
      getSessionProtocol,
      isSessionClosing: (sessionId) => closingTerminalSessions.has(sessionId),
      getActiveExecution: (sessionId) => activeSessionExecutions.get(sessionId),
      activeSends: activeSendKeysSessions,
      isCommandPending: (sessionId) => pendingSessionWriteApprovals.has(sessionId),
      isTransferActive: isSessionTransferActive,
      resolveOwner: resolveTerminalOwnerWebContents,
      invokeRenderer: (op, rendererParams, options) => {
        if (!invokeVaultAgentFn) {
          return Promise.resolve({ ok: false, error: "Terminal key sender is unavailable." });
        }
        return invokeVaultAgentFn(op, rendererParams, options);
      },
      readContext: (readParams, readOptions) => handleReadContext(readParams, readOptions),
      isCancelled: (chatSessionId) => Boolean(chatSessionId) && isChatSessionCancelled(chatSessionId),
    });
  }
  return _sendKeysHandler;
}

let builtinRpcHandlerRegistry = null;

function getBuiltinRpcHandlerRegistry() {
  if (!builtinRpcHandlerRegistry) {
    builtinRpcHandlerRegistry = buildBuiltinRpcHandlerRegistry({
      "session.environment": handleGetContext,
      "meta.status": handleGetStatus,
      "attachment.list": handleListAttachments,
      "attachment.read": handleReadAttachment,
      "harness.terminal.read_context": handleReadContext,
      "harness.remote_desktop.read_screen": handleReadRemoteScreen,
      "terminal.execute": handleExec,
      "terminal.sendKeys": (params) => getSendKeysHandler()(params),
      // terminal_execute_bulk is intercepted in dispatchCore (preflight, one
      // fresh approval, fan-out). Reaching the registry means that path was
      // bypassed, so refuse instead of running unapproved.
      "terminal.executeBulk": () => ({
        ok: false,
        error: "terminal_execute_bulk must be dispatched through the bulk executor.",
      }),
      "sftp.list": handleSftpList,
      "sftp.read": handleSftpRead,
      "sftp.write": handleSftpWrite,
      "sftp.download": handleSftpDownload,
      "sftp.upload": handleSftpUpload,
      "sftp.mkdir": handleSftpMkdir,
      "sftp.delete": handleSftpDelete,
      "sftp.rename": handleSftpRename,
      "sftp.stat": handleSftpStat,
      "sftp.chmod": handleSftpChmod,
      "sftp.home": handleSftpHome,
      "session.cancel": handleSetCancelled,
      "terminal.start": handleJobStart,
      "terminal.poll": handleJobPoll,
      "terminal.stop": handleJobStop,
      // terminal_start_bulk is intercepted in dispatchCore like terminal_execute_bulk.
      "terminal.startBulk": () => ({
        ok: false,
        error: "terminal_start_bulk must be dispatched through the bulk job starter.",
      }),
      "terminal.pollBulk": (params) => getJobBulkHandler().poll(params),
      "terminal.stopBulk": (params) => getJobBulkHandler().stop(params),
    });
  }
  return builtinRpcHandlerRegistry;
}

async function dispatch(method, params, approvalContext = {}) {
  if (pluginAgentDelegations.isReserved(params?.chatSessionId)) {
    return pluginAgentDelegations.dispatch(method, params, approvalContext,
      (approved) => dispatchCore(method, params, approved));
  }
  return dispatchCore(method, params, approvalContext);
}

async function dispatchCore(method, params, approvalContext = {}) {
  const delegated = pluginAgentDelegations.isApproved(approvalContext);
  if (delegated) debugLog("Delegated dispatch", { method });
  else debugLog("dispatch", { method, params, permissionMode });

  if (!method.startsWith("netcatty/")) {
    if (params?.chatSessionId === EXTERNAL_MCP_CHAT_SESSION_ID && params.sessionId) {
      const scopeErr = validateSessionScope(params.sessionId, params.chatSessionId, params.scopedSessionIds);
      if (scopeErr) return { ok: false, error: scopeErr };
    }
    const capabilityResult = await dispatchCapabilityRpc(method, params || {}, approvalContext);
    if (capabilityResult !== getCapabilityRpcDispatchMod().UNROUTED) {
      return capabilityResult;
    }
  }

  const CAPABILITY_SURFACES = getCapabilitySurfaces();
  const capability = getCapabilityByRpcMethod(method, CAPABILITY_SURFACES.BUILTIN);
  const sessionWriteLockId = (capability?.id === "terminal.execute" || capability?.id === "terminal.start")
    ? params?.sessionId
    : null;
  pruneCompletedBackgroundJobs();
  pruneCompletedWorkerRoutes();

  const approvalTarget = getApprovalTarget(params);
  const permission = delegated ? { allowed: !isChatSessionCancelled(params?.chatSessionId), requiresApproval: false }
    : evaluatePermissionWithGrants({
    rpcMethod: method,
    surface: CAPABILITY_SURFACES.BUILTIN,
    permissionMode,
    params,
    context: {
      chatSessionCancelled: isChatSessionCancelled(params?.chatSessionId),
      hostId: approvalTarget?.hostId,
    },
  }, permissionGrantsSnapshot);
  if (!permission.allowed) {
    return { ok: false, error: permission.error };
  }

  if (capability?.id === "terminal.executeBulk") {
    // Plugin-delegated agents never get fan-out execution.
    if (delegated) return { ok: false, error: "terminal_execute_bulk is not available to this client." };
    return getExecBulkHandler().run(params, approvalContext, permission);
  }

  if (capability?.id === "terminal.sendKeys") {
    // Plugin-delegated agents never get keystroke injection. Check the Safety
    // setting before approval so a disabled tool never prompts the user.
    if (delegated) return { ok: false, error: "terminal_send_keys is not available to this client." };
    if (!sendKeysEnabled) {
      const { SEND_KEYS_DISABLED_MESSAGE } = require("./mcpServerBridge/sendKeys.cjs");
      return { ok: false, code: "SEND_KEYS_DISABLED", error: SEND_KEYS_DISABLED_MESSAGE };
    }
  }

  if (capability?.id === "terminal.startBulk" || capability?.id === "terminal.pollBulk" || capability?.id === "terminal.stopBulk") {
    // Plugin-delegated agents never get fan-out execution.
    if (delegated) return { ok: false, error: `${capability.surfaces?.builtin?.mcpTool || method} is not available to this client.` };
    if (capability.id === "terminal.startBulk") return getJobBulkHandler().start(params, approvalContext, permission);
  }

  // Validate session scope *first* so out-of-scope callers cannot infer the
  // existence or activity of foreign sessions through busy-state error
  // messages, and so requests fail fast without blocking the write lock.
  if (method !== "netcatty/getContext" && params?.sessionId) {
    const scopeErr = validateSessionScope(params.sessionId, params?.chatSessionId, params?.scopedSessionIds);
    if (scopeErr) return { ok: false, error: scopeErr };
  }

  if (
    (capability?.id === "terminal.execute" || capability?.id === "terminal.start")
    && params?.sessionId
    && closingTerminalSessions.has(params.sessionId)
  ) {
    return { ok: false, error: `Session "${params.sessionId}" is closing.` };
  }

  if ((capability?.id === "terminal.execute" || capability?.id === "terminal.start") && params?.sessionId) {
    const busy = getSessionBusyError(params.sessionId);
    if (busy) return busy;
  }

  if (sessionWriteLockId) {
    const pendingMethod = pendingSessionWriteApprovals.get(sessionWriteLockId);
    if (pendingMethod) {
      return {
        ok: false,
        error: "Session already has another command request awaiting approval or startup. Wait for it to finish before starting a new command.",
      };
    }
    pendingSessionWriteApprovals.set(sessionWriteLockId, method);
  }

  const tracksSessionActivity = Boolean(
    params?.sessionId
    && (
      capability?.id === "terminal.execute"
      || capability?.id === "terminal.start"
      || capability?.id === "terminal.sendKeys"
      || capability?.id?.startsWith("sftp.")
    )
  );
  const activityStarted = tracksSessionActivity
    ? sessionIdleManager.beginActivity(params?.chatSessionId, params.sessionId)
    : false;

  try {
    // Confirm mode: request user approval for write operations.
    // netcatty/jobStop bypasses approval — it's a stop/cancel action that
    // must remain available even if the renderer is unavailable; otherwise
    // a runaway terminal_start job could not be interrupted at all.
    // Fresh-only capabilities (terminal_send_keys) are never covered by an
    // earlier "allow for this session" approval.
    const requireFreshApproval = capability?.policy?.requiresFreshApproval === true;
    if (permission.requiresApproval
      && (requireFreshApproval || !sessionApprovedExternalSockets.has(approvalContext.externalSocket))) {
      const { chatSessionId, ...toolArgs } = params || {};
      const approved = await requestApprovalFromRenderer(method, toolArgs, chatSessionId, {
        ...approvalContext,
        target: approvalTarget,
        ...(requireFreshApproval ? { requireFreshApproval: true } : {}),
      });
      if (!approved) {
        return { ok: false, error: getCapabilitiesPolicy().USER_DENIED_MESSAGE };
      }
    }
    if (
      (capability?.id === "terminal.execute" || capability?.id === "terminal.start")
      && params?.sessionId
    ) {
      const scopeErr = validateSessionScope(
        params.sessionId,
        params?.chatSessionId,
        params?.scopedSessionIds,
      );
      if (scopeErr) return { ok: false, error: scopeErr };
      if (closingTerminalSessions.has(params.sessionId)) {
        return { ok: false, error: `Session "${params.sessionId}" is closing.` };
      }
    }
    const handler = getBuiltinRpcHandlerRegistry().get(method);
    if (!handler) {
      throw new Error(`Unknown method: ${method}`);
    }
    // Approval may have waited across a privacy-policy change. Check at execution,
    // not only when the managed request entered the dispatcher.
    approvalContext.beforeExecute?.();
    if (capability?.id === "terminal.execute" && params?.sessionId && !sessions?.get?.(params.sessionId)) {
      return await handleWorkerTerminalExec(params, approvalContext.beforeExecute);
    }
    if (capability?.id === "terminal.start" && params?.sessionId && !sessions?.get?.(params.sessionId)) {
      return await handleWorkerJobStart(params, approvalContext.beforeExecute);
    }
    if (capability?.id === "terminal.poll" && workerBackgroundJobs.has(params?.jobId)) {
      return await handleWorkerJobPoll(params, approvalContext.beforeExecute);
    }
    if (capability?.id === "terminal.stop" && workerBackgroundJobs.has(params?.jobId)) {
      return await handleWorkerJobStop(params, approvalContext.beforeExecute);
    }
    return await handler(params, approvalContext);
  } finally {
    if (activityStarted) {
      sessionIdleManager.endActivity(params?.chatSessionId, params.sessionId);
    }
    if (sessionWriteLockId) {
      pendingSessionWriteApprovals.delete(sessionWriteLockId);
    }
  }
}

// ── Handler: getContext ──

async function handleGetContext(params, approvalContext) {
  const delegated = pluginAgentDelegations.isApproved(approvalContext);
  debugLog("handleGetContext:start", delegated ? { delegated: true } : { params, sessionCount: sessions?.size || 0 });
  const toolHints = delegated ? null : buildMcpToolHints();
  if (!sessions) {
    if (delegated) return { environment: "netcatty-terminal", description: "No host-selected terminal sessions are available.", hosts: [], hostCount: 0 };
    return {
      hosts: [],
      instructions: "No sessions available.",
      tools: toolHints,
    };
  }

  // chatSessionId may be passed via env for per-scope metadata lookup
  const chatSessionId = params?.chatSessionId || null;
  // External MCP clients use the reserved app-wide scope; refresh from the live
  // session map so newly opened terminals appear without waiting for a renderer push.
  // Only sync while External MCP is enabled — otherwise a stale client could
  // rebuild the cleared scope after disable/idle timeout.
  if (chatSessionId === EXTERNAL_MCP_CHAT_SESSION_ID) {
    if (!externalMcpActivityHook?.isEnabled?.()) {
      return {
        environment: "netcatty-terminal",
        description: "External MCP is disabled.",
        hosts: [],
        hostCount: 0,
        tools: toolHints,
      };
    }
    syncLiveSessionsToExternalScope(chatSessionId);
  }
  const explicitScopedIds = Array.isArray(params?.scopedSessionIds)
    ? params.scopedSessionIds
    : null;
  const resolvedScopedIds = resolveScopedSessionIds(chatSessionId, explicitScopedIds);
  if (resolvedScopedIds === null) {
    throw new Error("chatSessionId or scopedSessionIds is required.");
  }
  const hasScopedContext = true;
  const scopedIds = resolvedScopedIds ? new Set(resolvedScopedIds) : null;

  const hosts = [];
  const addedHostIds = new Set();
  // When a scoped context exists but currently resolves to zero sessions, treat
  // it as "no access" rather than falling back to all sessions.
  if (hasScopedContext && (!resolvedScopedIds || resolvedScopedIds.length === 0)) {
    return {
      environment: "netcatty-terminal",
      description: chatSessionId === EXTERNAL_MCP_CHAT_SESSION_ID
        ? "No dedicated AI terminals are open. Use vault_hosts_list and host_open to open one; user tabs are not exposed."
        : "No hosts are available in the current scope.",
      hosts: [],
      hostCount: 0,
      ...(delegated ? {} : { tools: toolHints }),
    };
  }
  for (const [sessionId, session] of sessions.entries()) {
    if (scopedIds && !scopedIds.has(sessionId)) continue;
    const ptyStream = session.stream || session.pty || session.proc;
    const sshClient = session.conn || session.sshClient;
    const hasCommandablePty = ptyStream && typeof ptyStream.write === "function";
    const hasSshExec = sshClient && typeof sshClient.exec === "function";
    const hasSerialPort = session.serialPort && typeof session.serialPort.write === "function";
    const hasTransport = hasCommandablePty || hasSshExec || hasSerialPort;
    // Look up metadata scoped to this chat session.
    const scopeMeta = getSessionMeta(sessionId, chatSessionId);
    // Disconnected/reconnecting tabs keep their session entry (SSH
    // auto-reconnect reuses the sessionId), so keep them visible with
    // connected:false instead of hiding them — otherwise the agent cannot
    // see or wait for a tab it opened and reopens it as a duplicate.
    // Without scoped metadata the session is not in this agent's scope.
    if (!hasTransport && !scopeMeta) continue;
    const meta = scopeMeta || {};
    hosts.push({
      sessionId,
      hostname: meta.hostname || session.hostname || "",
      label: meta.label || session.label || "",
      os: meta.os || "",
      username: meta.username || session.username || "",
      protocol: meta.protocol || session.protocol || session.type || "",
      shellType: meta.shellType || session.shellKind || "",
      deviceType: meta.deviceType || "",
      connected: meta.connected !== undefined ? meta.connected : hasTransport,
      hostId: meta.hostId || "",
      hostChain: meta.hostChain || [],
      activePortForwards: meta.activePortForwards || [],
    });
    addedHostIds.add(sessionId);
  }

  if (resolvedScopedIds?.length) {
    for (const sessionId of resolvedScopedIds) {
      if (addedHostIds.has(sessionId)) continue;
      const meta = getSessionMeta(sessionId, chatSessionId);
      if (!meta) continue;
      // Keep disconnected/reconnecting sessions listed with connected:false so
      // the agent can wait on the existing sessionId instead of reopening the
      // host as a duplicate tab (SSH auto-reconnect preserves the sessionId).
      hosts.push(buildHostFromMetadata(sessionId, meta));
      addedHostIds.add(sessionId);
    }
  }

  if (pluginAgentDelegations.isApproved(approvalContext)) {
    // Do not query or serialize app-wide tunnel/tool inventory for a delegated
    // conversation. Its core-owned scope already selected the session metadata.
    return { environment: "netcatty-terminal", description: "Use only these host-selected session IDs.",
      hosts, hostCount: hosts.length };
  }
  let activePortForwardTunnels = [];
  try {
    activePortForwardTunnels = await listActivePortForwards();
  } catch {
    activePortForwardTunnels = [];
  }

  return {
    environment: "netcatty-terminal",
    description: appendVaultAgentGuidance(
      "You are operating inside Netcatty, a multi-session terminal manager. " +
      "The available sessions may be remote hosts, local terminals, Mosh-backed shells, or serial port connections (network devices, embedded systems). " +
      "Use the provided tools to execute commands through the sessions exposed by Netcatty. " +
      buildTerminalToolGuidance(toolHints) +
      "Serial sessions (protocol: serial, shellType: raw) do not run a standard shell — commands are sent as-is. " +
      "A session listed with connected false is still in the scope. SSH auto-reconnect keeps the same sessionId: wait and retry that session while it reconnects. Inactive disconnected or restored tabs may require user action; host_open reuses connected or connecting sessions by default and opens a connection when none is usable. " +
      "Network device sessions (deviceType: network) use vendor CLIs (Huawei VRP, Cisco IOS, etc.) — commands are sent as-is without shell wrapping, and exit codes are unavailable. " +
      "Vault snippets, port forwarding rules/tunnels, and SFTP read/write tools are available when exposed in the tool list. " +
      "Always prefer these tools over suggesting the user to do things manually.",
    ),
    hosts,
    hostCount: hosts.length,
    activePortForwardTunnels,
    tools: toolHints,
  };
}

function handleGetStatus() {
  const cliDiscoveryFilePath = getActiveCliDiscoveryFilePath();
  // Repair the discovery pointer before reporting on it, so a mid-session
  // out-of-band deletion is visible to callers as already self-healed.
  ensureCliDiscoveryFile();
  return {
    ok: true,
    environment: "netcatty-terminal",
    permissionMode,
    approvalTimeoutMs: APPROVAL_TIMEOUT_MS,
    commandTimeoutMs,
    maxIterations,
    tcpPort,
    sessionCount: sessions?.size || 0,
    scopedContextCount: scopedMetadata.size,
    activeExecutionCount: activePtyExecs.size,
    activeSftpOperationCount: activeSessionSftpOps.size,
    activeChatExecutionCount: activeExecChatSessions.size,
    pendingApprovalCount: pendingApprovals.size,
    discoveryFilePath: cliDiscoveryFilePath || null,
    discoveryFilePresent: Boolean(cliDiscoveryFilePath && existsSync(cliDiscoveryFilePath)),
  };
}

function setPermissionGrants(grants) {
  const { sanitizePermissionGrants } = require("../shared/permissionGrants.cjs");
  permissionGrantsSnapshot = sanitizePermissionGrants(grants);
}

function getPermissionGrants() {
  return permissionGrantsSnapshot;
}

function applyChatSessionCancelled(chatSessionId, cancelled) {
  if (!chatSessionId || typeof chatSessionId !== "string") {
    throw new Error("chatSessionId is required");
  }
  if (cancelled) {
    setChatSessionCancelled(chatSessionId, true);
    cancelPtyExecsForSession(chatSessionId);
    cancelBackgroundJobsForSession(chatSessionId);
    cancelWorkerBackgroundJobsForSession(chatSessionId);
    clearPendingApprovals(chatSessionId);
    void cancelSftpOpsForSession(chatSessionId);
    _sendKeysHandler?.cancelForChat(chatSessionId);
  } else {
    setChatSessionCancelled(chatSessionId, false);
  }
  return {
    ok: true,
    chatSessionId,
    cancelled: !!cancelled,
  };
}

async function handleSetCancelled(params) {
  const chatSessionId = params?.chatSessionId;
  const cancelled = params?.cancelled !== false;
  return applyChatSessionCancelled(chatSessionId, cancelled);
}

let _sftpHandlerApi = null;
function getSftpHandlerApi() {
  if (!_sftpHandlerApi) {
    const { createSftpHandlerApi } = require("./mcpServerBridge/sftpHandlers.cjs");
    _sftpHandlerApi = createSftpHandlerApi({
      get commandTimeoutMs() { return commandTimeoutMs; },
      get sessions() { return sessions; },
      get terminalWorkerManager() { return terminalWorkerManager; },
      sftpBridge, registerSftpOp, setTimeout, clearTimeout, AbortController, Promise, Error,
      createTransferId: () => require("node:crypto").randomUUID(),
      reportTransferEvent: (payload) => broadcastApprovalEvent("netcatty:sftp:global-transfer", payload),
      get transferBridge() { return fileTransferBridge; },
    });
  }
  return _sftpHandlerApi;
}
const getSessionSftpEncodingStateKey = (...args) => getSftpHandlerApi().getSessionSftpEncodingStateKey(...args);
const withSessionBackedSftp = (...args) => getSftpHandlerApi().withSessionBackedSftp(...args);
const handleSftpList = (...args) => getSftpHandlerApi().handleSftpList(...args);
const handleSftpRead = (...args) => getSftpHandlerApi().handleSftpRead(...args);
const handleSftpWrite = (...args) => getSftpHandlerApi().handleSftpWrite(...args);
const handleSftpDownload = (...args) => getSftpHandlerApi().handleSftpDownload(...args);
const handleSftpUpload = (...args) => getSftpHandlerApi().handleSftpUpload(...args);
const handleSftpMkdir = (...args) => getSftpHandlerApi().handleSftpMkdir(...args);
const handleSftpDelete = (...args) => getSftpHandlerApi().handleSftpDelete(...args);
const handleSftpRename = (...args) => getSftpHandlerApi().handleSftpRename(...args);
const handleSftpStat = (...args) => getSftpHandlerApi().handleSftpStat(...args);
const handleSftpChmod = (...args) => getSftpHandlerApi().handleSftpChmod(...args);
const handleSftpHome = (...args) => getSftpHandlerApi().handleSftpHome(...args);

// ── Handler: exec ──

let _execHandlerApi = null;
function getExecHandlerApi() {
  if (!_execHandlerApi) {
    const { createExecHandlerApi } = require("./mcpServerBridge/execHandlers.cjs");
    _execHandlerApi = createExecHandlerApi({
      get sessions() { return sessions; },
      get commandTimeoutMs() { return commandTimeoutMs; },
      DEFAULT_BACKGROUND_JOB_TIMEOUT_MS, DEFAULT_BACKGROUND_JOB_POLL_INTERVAL_MS, MAX_BACKGROUND_JOB_OUTPUT_CHARS,
      backgroundJobs, activePtyExecs,
      debugLog, getSessionMeta, checkCommandSafetyForShell, checkCommandSafetyCommonOnly, resolveSessionBlocklistShellKind, reserveSessionExecution, releaseSessionExecution,
      beginChatExecution, execViaRawPty, execViaPty, execViaChannel, startPtyJob,
      getFreshIdlePrompt, echoCommandToSession, createBackgroundJobId, storeCompletedJobOutput,
      serializeBackgroundJob, validateSessionScope, Date, Error,
    });
  }
  return _execHandlerApi;
}
const resolveExecContext = (...args) => getExecHandlerApi().resolveExecContext(...args);
const preflightExec = (...args) => getExecHandlerApi().preflightExec(...args);
const preflightJobStart = (...args) => getExecHandlerApi().preflightJobStart(...args);
const handleExec = (...args) => getExecHandlerApi().handleExec(...args);
const handleJobStart = (...args) => getExecHandlerApi().handleJobStart(...args);
const getScopedJob = (...args) => getExecHandlerApi().getScopedJob(...args);
const handleJobPoll = (...args) => getExecHandlerApi().handleJobPoll(...args);
const handleJobStop = (...args) => getExecHandlerApi().handleJobStop(...args);

// terminal_execute_bulk: validate every target, ask once, then fan out.
function execOnSessionForBulk(params, executionContext) {
  // Mirrors dispatchCore: sessions not in the main-process map live in the terminal worker.
  if (!sessions?.get?.(params.sessionId)) {
    return handleWorkerTerminalExec(params, executionContext.beforeExecute, { chatLockHeld: true });
  }
  return handleExec(params, executionContext);
}
let _execBulkHandler = null;
function getExecBulkHandler() {
  if (!_execBulkHandler) {
    const { createExecBulkHandler } = require("./mcpServerBridge/execBulk.cjs");
    const { USER_DENIED_MESSAGE, CHAT_SESSION_CANCELLED_MESSAGE } = getCapabilitiesPolicy();
    _execBulkHandler = createExecBulkHandler({
      getSessions: () => sessions,
      getSessionMeta,
      validateSessionScope,
      closingTerminalSessions,
      getSessionBusyError,
      pendingSessionWriteApprovals,
      getActiveChatExecution,
      beginChatExecution,
      isChatSessionCancelled,
      preflightMainExec: preflightExec,
      preflightWorkerExec,
      execOnSession: execOnSessionForBulk,
      requestApproval: requestApprovalFromRenderer,
      sessionIdleManager,
      getCommandTimeoutMs: () => commandTimeoutMs,
      getLivePermission: (params) => evaluateRpcPermission({
        rpcMethod: "netcatty/execBulk",
        surface: getCapabilitySurfaces().BUILTIN,
        permissionMode,
        params,
        context: { chatSessionCancelled: isChatSessionCancelled(params?.chatSessionId) },
      }),
      cancelExecsForChat: (chatSessionId) => {
        cancelPtyExecsForSession(chatSessionId);
        cancelWorkerExecsForChat(chatSessionId);
      },
      USER_DENIED_MESSAGE,
      CHAT_SESSION_CANCELLED_MESSAGE,
      debugLog,
    });
  }
  return _execBulkHandler;
}
// terminal_start_bulk / terminal_poll_bulk / terminal_stop_bulk: background jobs on many sessions.
let _jobBulkHandler = null;
function getJobBulkHandler() {
  if (!_jobBulkHandler) {
    const { createJobBulkHandler } = require("./mcpServerBridge/jobBulk.cjs");
    const { USER_DENIED_MESSAGE, CHAT_SESSION_CANCELLED_MESSAGE } = getCapabilitiesPolicy();
    _jobBulkHandler = createJobBulkHandler({
      getSessions: () => sessions,
      getSessionMeta,
      validateSessionScope,
      closingTerminalSessions,
      getSessionBusyError,
      pendingSessionWriteApprovals,
      isChatSessionCancelled,
      preflightMainJobStart: preflightJobStart,
      preflightWorkerJobStart,
      // Mirrors dispatchCore: sessions not in the main-process map live in the terminal worker.
      startJobOnSession: (params, beforeExecute) => (sessions?.get?.(params.sessionId)
        ? handleJobStart(params, { beforeExecute })
        : handleWorkerJobStart(params, beforeExecute)),
      pollJob: (params) => (workerBackgroundJobs.has(params.jobId)
        ? handleWorkerJobPoll(params)
        : handleJobPoll(params)),
      stopJob: (params) => (workerBackgroundJobs.has(params.jobId)
        ? handleWorkerJobStop(params)
        : handleJobStop(params)),
      requestApproval: requestApprovalFromRenderer,
      sessionIdleManager,
      getLivePermission: (params) => evaluateRpcPermission({
        rpcMethod: "netcatty/jobStartBulk",
        surface: getCapabilitySurfaces().BUILTIN,
        permissionMode,
        params,
        context: { chatSessionCancelled: isChatSessionCancelled(params?.chatSessionId) },
      }),
      USER_DENIED_MESSAGE,
      CHAT_SESSION_CANCELLED_MESSAGE,
    });
  }
  return _jobBulkHandler;
}
let _configAndCleanupApi = null;
function getConfigAndCleanupApi() {
  if (!_configAndCleanupApi) {
    const { createConfigAndCleanupApi } = require("./mcpServerBridge/configAndCleanup.cjs");
    _configAndCleanupApi = createConfigAndCleanupApi({
      get authToken() { return authToken; },
      get permissionMode() { return permissionMode; },
      get sendKeysEnabled() { return sendKeysEnabled; },
      process, existsSync, path, __dirname, toUnpackedAsarPath, DEBUG_MCP,
      getScopedSessionIds, scopedMetadata, scopedAttachments, cancelledChatSessions, cancelBackgroundJobsForSession,
      cancelWorkerBackgroundJobsForSession,
      cancelWorkerBackgroundJobsForTerminalSession,
      clearPendingApprovals, cancelSftpOpsForSession, sftpBridge,
      get terminalWorkerManager() { return terminalWorkerManager; },
      preserveIdleSessionCleanup: sessionIdleManager.scopeCleared,
      clearOpenedSessionScope: openedSessionOwnership.clearScope,
    });
  }
  return _configAndCleanupApi;
}
const resolveMcpServerRuntimeCommand = (...args) => getConfigAndCleanupApi().resolveMcpServerRuntimeCommand(...args);
const buildMcpServerConfig = (...args) => getConfigAndCleanupApi().buildMcpServerConfig(...args);
const cleanupScopedMetadata = (...args) => getConfigAndCleanupApi().cleanupScopedMetadata(...args);

function cleanup() {
  pluginAgentDelegations.shutdown();
  try { disposeWorkerSessionClosed?.dispose?.(); } catch { /* ignore */ }
  disposeWorkerSessionClosed = null;
  shutdownHost();
}

// Keep identifier exports so Node 22's CJS namespace analysis also preserves the
// existing named exports consumed by renderer-side harness tests.
const registerPluginAgentDelegation = (...args) => pluginAgentDelegations.register(...args);
const getPluginAgentMcpConfiguration = (id, tag) => pluginAgentDelegations.configuration(id, tag);
const isPluginAgentConversation = (id) => pluginAgentDelegations.isReserved(id);
const assertPluginAgentCaller = (id, senderId, tag) => pluginAgentDelegations.assertCaller(id, senderId, tag);
const onPluginAgentRelease = (id, tag, cancel) => pluginAgentDelegations.onRelease(id, tag, cancel);

const beginPluginAgentModelRequest = (id, senderId, tag) => pluginAgentDelegations.beginModelRequest(id, senderId, tag);
function getPluginAgentJobTarget(jobId, chatSessionId) {
  if (!pluginAgentDelegations.isReserved(chatSessionId)) return null;
  const job = workerBackgroundJobs.get(jobId) ?? backgroundJobs.get(jobId);
  return job?.chatSessionId === chatSessionId && typeof job.sessionId === "string" ? job.sessionId : null;
}

module.exports = {
  getPluginAgentJobTarget,
  beginPluginAgentModelRequest,
  registerPluginAgentDelegation,
  getPluginAgentMcpConfiguration,
  isPluginAgentConversation,
  assertPluginAgentCaller,
  onPluginAgentRelease,
  init,
  setCommandBlocklist,
  getCommandBlocklist,
  setCommandTimeout,
  getCommandTimeoutMs,
  setSessionIdleTimeoutMinutes,
  getSessionIdleTimeoutMinutes,
  reportOpenedSessionActivity,
  setMaxIterations,
  getMaxIterations,
  setPermissionMode,
  setSendKeysEnabled,
  getSendKeysEnabled,
  getPermissionMode,
  setPermissionGrants,
  getPermissionGrants,
  setChatSessionCancelled,
  applyChatSessionCancelled,
  checkCommandSafetyForShell,
  checkCommandSafetyCommonOnly,
  resolveSessionBlocklistShellKind,
  updateSessionMetadata,
  updateLiveSessionMetadata,
  mergeSessionMetadata,
  updateAttachmentMetadata,
  handleListAttachments,
  handleReadAttachment,
  getScopedSessionIds,
  getOrCreateHost,
  ensureCliDiscoveryFile,
  ensureCliDiscoveryFileAsync,
  buildMcpServerConfig,
  activePtyExecs,
  cancelBackgroundJobsForSession,
  cancelAllPtyExecs,
  cancelPtyExecsForSession,
  cancelWorkerBackgroundJobsForSession,
  cancelWorkerBackgroundJobsForTerminalSession,
  hasActiveWorkerJobForTerminalSession,
  cancelSftpOpsForSession,
  getSessionMeta,
  forgetClosedTerminalSession,
  cleanupScopedMetadata,
  cleanup,
  shutdownHost,
  setMainWindowGetter,
  setVaultAgentInvoker,
  setExternalMcpHooks,
  disconnectExternalMcpClients,
  issueExternalMcpAuthToken,
  attachExternalMcpClient,
  revokeExternalMcpAuthToken,
  getExternalMcpAuthToken,
  syncLiveSessionsToExternalScope,
  requestApprovalFromRenderer,
  resolveApprovalFromRenderer,
  cancelApprovalTimeoutFromRenderer,
  clearPendingApprovals,
  reserveSessionExecution,
  releaseSessionExecution,
  getSessionBusyError,
  rehydrateWorkerPromptForExec: runWorkerPromptRehydrationPreflight,
  dispatchBuiltinRpc: dispatch,
  EXTERNAL_MCP_CHAT_SESSION_ID,
};
