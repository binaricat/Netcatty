/**
 * SSH Bridge - Handles SSH connections, sessions, and related operations
 * Extracted from main.cjs for single responsibility
 */

const net = require("node:net");
const fs = require("node:fs");
const path = require("node:path");
const { randomUUID } = require("node:crypto");
const os = require("node:os");
const crypto = require("node:crypto");
const { exec } = require("node:child_process");
let _ssh2 = null;
function getSsh2() {
  if (!_ssh2) {
    require("./boringSslDhCompat.cjs").installBoringSslDhCompat();
    _ssh2 = require("ssh2");
  }
  return _ssh2;
}
if (!process.versions?.electron) {
  getSsh2();
}
let _netcattyAgentCtor = null;
function getNetcattyAgentCtor() {
  if (!_netcattyAgentCtor) ({ NetcattyAgent: _netcattyAgentCtor } = require("./netcattyAgent.cjs"));
  return _netcattyAgentCtor;
}
const keyboardInteractiveHandler = require("./keyboardInteractiveHandler.cjs");
const passphraseHandler = require("./passphraseHandler.cjs");
const fidoPromptHandler = require("./fidoPromptHandler.cjs");
const hostKeyVerifier = require("./hostKeyVerifier.cjs");
let _proxyUtilsMod = null;
function getProxyUtils() {
  if (!_proxyUtilsMod) _proxyUtilsMod = require("./proxyUtils.cjs");
  return _proxyUtilsMod;
}
const createProxySocket = (...args) => getProxyUtils().createProxySocket(...args);
const runWhenProxyConnectionReady = (...args) => getProxyUtils().runWhenProxyConnectionReady(...args);
const attachX11Forwarding = (...args) => require("./x11Forwarding.cjs").attachX11Forwarding(...args);
const { createPtyOutputBuffer } = require("./ptyOutputBuffer.cjs");
const hashicorpVault = require("./hashicorpVaultBridge.cjs");

const PREFERRED_KEY_NAMES = ["id_ed25519", "id_ecdsa", "id_rsa", "id_dsa"];
const SSH_KEY_PATTERN = /^id_[a-z0-9_-]+$/i;
let _sshAuthHelperMod = null;
function getSshAuthHelper() {
  if (!_sshAuthHelperMod) _sshAuthHelperMod = require("./sshAuthHelper.cjs");
  return _sshAuthHelperMod;
}
const buildAuthHandler = (...args) => getSshAuthHelper().buildAuthHandler(...args);
const createKeyboardInteractiveHandler = (...args) => getSshAuthHelper().createKeyboardInteractiveHandler(...args);
const createOrderedStringAuthHandler = (...args) => getSshAuthHelper().createOrderedStringAuthHandler(...args);
const createAuthPhase = (...args) => getSshAuthHelper().createAuthPhase(...args);
const markAuthPhasePartialSuccess = (...args) => getSshAuthHelper().markAuthPhasePartialSuccess(...args);
const canRepeatKeyboardInteractive = (...args) => getSshAuthHelper().canRepeatKeyboardInteractive(...args);
const shouldSkipKiPasswordAutoFill = (...args) => getSshAuthHelper().shouldSkipKiPasswordAutoFill(...args);
const applyAuthToConnOpts = (...args) => getSshAuthHelper().applyAuthToConnOpts(...args);
const authSafeSend = (...args) => getSshAuthHelper().safeSend(...args);
const requestPassphrasesForEncryptedKeys = (...args) => getSshAuthHelper().requestPassphrasesForEncryptedKeys(...args);
const isKeyEncrypted = (...args) => getSshAuthHelper().isKeyEncrypted(...args);
const findDefaultPrivateKey = (...args) => getSshAuthHelper().findDefaultPrivateKey(...args);
const findAllDefaultPrivateKeys = (...args) => getSshAuthHelper().findAllDefaultPrivateKeys(...args);
const findAllDefaultPrivateKeysFromHelper = (...args) => getSshAuthHelper().findAllDefaultPrivateKeys(...args);
const getSshAgentSocket = (...args) => getSshAuthHelper().getSshAgentSocket(...args);
const getAvailableSystemAgentSocket = (...args) => getSshAuthHelper().getAvailableAgentSocket(...args);
const getAvailableForwardingAgentSocket = (...args) => getSshAuthHelper().getAvailableForwardingAgentSocket(...args);
const prepareSystemSshAgentForAuth = (...args) => getSshAuthHelper().prepareSystemSshAgentForAuth(...args);
const readFileNoFollow = (...args) => getSshAuthHelper().readFileNoFollow(...args);
const expandIdentityFilePath = (...args) => getSshAuthHelper().expandIdentityFilePath(...args);
const isAutoFillablePasswordChallenge = (...args) => getSshAuthHelper().isAutoFillablePasswordChallenge(...args);
const preparePrivateKeyForAuth = (...args) => getSshAuthHelper().preparePrivateKeyForAuth(...args);
const loadIdentityFileForAuth = (...args) => getSshAuthHelper().loadIdentityFileForAuth(...args);
const loadFirstIdentityFileForAuth = (...args) => getSshAuthHelper().loadFirstIdentityFileForAuth(...args);
const hasUserConfiguredKey = (...args) => getSshAuthHelper().hasUserConfiguredKey(...args);
const isPasswordProvided = (...args) => getSshAuthHelper().isPasswordProvided(...args);
const looksLikeSkOpenSshMaterial = (...args) => getSshAuthHelper().looksLikeSkOpenSshMaterial(...args);
const identityFilesLookLikeSk = (...args) => getSshAuthHelper().identityFilesLookLikeSk(...args);
const isPassphraseCancelledError = (...args) => getSshAuthHelper().isPassphraseCancelledError(...args);

const sessionLogStreamManager = require("./sessionLogStreamManager.cjs");
let _shellUtilsMod = null;
function getShellUtils() {
  if (!_shellUtilsMod) _shellUtilsMod = require("./ai/shellUtils.cjs");
  return _shellUtilsMod;
}
const trackSessionIdlePrompt = (...args) => getShellUtils().trackSessionIdlePrompt(...args);
const looksLikeIdleAutoLogout = (...args) => getShellUtils().looksLikeIdleAutoLogout(...args);
let _zmodemHelperMod = null;
function getZmodemHelper() {
  if (!_zmodemHelperMod) _zmodemHelperMod = require("./zmodemHelper.cjs");
  return _zmodemHelperMod;
}
const createZmodemSentry = (...args) => getZmodemHelper().createZmodemSentry(...args);
const waitForWritableDrain = (...args) => getZmodemHelper().waitForWritableDrain(...args);
const tempDirBridge = require("./tempDirBridge.cjs");
const {
  buildAlgorithms,
  _resetAlgorithmSupportCacheForTests,
} = require("./sshAlgorithms.cjs");
const { enableSshNoDelay, enableTcpNoDelay } = require("./tcpNoDelay.cjs");
const { createSshPingLatencyProbe } = require("./sshBridge/sshPingLatency.cjs");
const {
  formatChainHopAddress,
  resolveChainHopAddress,
} = require("./sshBridge/chainProgress.cjs");
const {
  configureTerminalSessionDataEmitter,
} = require("./emitTerminalSessionData.cjs");
let _startSessionMod = null;
function getStartSessionMod() {
  if (!_startSessionMod) _startSessionMod = require("./sshBridge/startSession.cjs");
  return _startSessionMod;
}
const cancelTestConnection = (...args) => getStartSessionMod().cancelTestConnection(...args);
const resolveSshConnectionTimeouts = (...args) => getStartSessionMod().resolveSshConnectionTimeouts(...args);
const { ensureMacLocalNetworkAccess, attachMacLocalNetworkProbeResult } = require("./macLocalNetworkAccess.cjs");

function quoteShellArg(value) {
  return "'" + String(value).replace(/'/g, "'\\''") + "'";
}

function hasUsableProxy(proxy) {
  if (!proxy) return false;
  if (proxy.type === "command") return !!proxy.command?.trim();
  return !!(proxy.host && proxy.port);
}

const WIN_SSH_AGENT_PIPE = "\\\\.\\pipe\\openssh-ssh-agent";

/**
 * Check if an SSH agent is available on Windows by connecting to the
 * well-known named pipe. fs.statSync is unreliable for named pipes (returns
 * EBUSY even when usable), so we use net.connect() as the authoritative check.
 * @returns {Promise<{ running: boolean, startupType: string | null, error: string | null }>}
 */
function checkWindowsSshAgent() {
  if (process.platform !== "win32") {
    return Promise.resolve({ running: true, startupType: null, error: null });
  }
  const net = require("net");
  return new Promise((resolve) => {
    const socket = net.connect(WIN_SSH_AGENT_PIPE);
    let settled = false;
    const finish = (ok, error) => {
      if (settled) return;
      settled = true;
      try { socket.destroy(); } catch {}
      resolve({
        running: ok,
        startupType: ok ? "running" : "stopped",
        error: ok ? null : (error || "SSH Agent pipe not connectable"),
      });
    };
    socket.setTimeout(1000);
    socket.once("connect", () => finish(true, null));
    socket.once("timeout", () => finish(false, "SSH Agent pipe connect timeout"));
    socket.once("error", (err) => finish(false, err.message));
  });
}

async function getAvailableAgentSocket() {
  if (process.platform === "win32") {
    const agentStatus = await checkWindowsSshAgent();
    log("Windows SSH Agent check", agentStatus);
    return agentStatus.running ? WIN_SSH_AGENT_PIPE : null;
  }

  return getAvailableSystemAgentSocket();
}

const SSH_DEBUG_REDACTED_KEYS = new Set([
  "password",
  "passphrase",
  "privateKey",
  "key",
  "certificate",
]);
let sshDebugLoggingEnabled = process.env.NETCATTY_SSH_DEBUG === "1";
let sshDebugLogFilePath = tempDirBridge.getTempFilePath("netcatty-ssh.log");

function sanitizeSshDebugValue(value, key = "") {
  if (SSH_DEBUG_REDACTED_KEYS.has(key)) return "[redacted]";
  if (Array.isArray(value)) return value.map((item) => sanitizeSshDebugValue(item));
  if (value && typeof value === "object") {
    const result = {};
    for (const [entryKey, entryValue] of Object.entries(value)) {
      result[entryKey] = sanitizeSshDebugValue(entryValue, entryKey);
    }
    return result;
  }
  return value;
}

function setSshDebugLoggingEnabled(enabled, options = {}) {
  sshDebugLoggingEnabled = !!enabled;
  if (typeof options.logFilePath === "string" && options.logFilePath.trim()) {
    sshDebugLogFilePath = options.logFilePath;
  }
}

function isSshDebugLoggingEnabled() {
  return sshDebugLoggingEnabled;
}

function getSshDebugLogFilePath() {
  return sshDebugLogFilePath;
}

function appendSshDiagnosticLog(msg, data, options = {}) {
  const enabled = Object.prototype.hasOwnProperty.call(options, "enabled")
    ? !!options.enabled
    : isSshDebugLoggingEnabled();
  if (!enabled) return;
  const safeData = data ? sanitizeSshDebugValue(data) : undefined;
  const line = `[${new Date().toISOString()}] ${msg} ${safeData ? JSON.stringify(safeData) : ""}\n`;
  try { fs.appendFileSync(sshDebugLogFilePath, line); } catch { }
  console.log("[SSH]", msg, safeData ? JSON.stringify(safeData, null, 2) : "");
}

const log = appendSshDiagnosticLog;
log.isEnabled = isSshDebugLoggingEnabled;

function createSshDiagnosticLogger(enabled) {
  const isEnabled = !!enabled;
  const logger = (msg, data) => appendSshDiagnosticLog(msg, data, { enabled: isEnabled });
  logger.isEnabled = () => isEnabled;
  return logger;
}

function shouldLogSshDebugMessage(msg) {
  if (typeof msg !== "string") return false;
  return /auth|publickey|keyboard|handshake|kex|newkeys|dh gex/i.test(msg);
}

function attachSshDebugLogger(connectOpts, logger = log) {
  if (typeof logger.isEnabled === "function" && !logger.isEnabled()) return;
  connectOpts.debug = (msg) => {
    if (shouldLogSshDebugMessage(msg)) {
      logger("ssh2 debug", { msg });
    }
  };
}

function logSshAlgorithms(label, algorithms, extra = {}, logger = log) {
  logger(`${label} algorithm configuration`, {
    ...extra,
    kex: algorithms.kex,
    cipher: algorithms.cipher,
    hmac: algorithms.hmac,
    serverHostKey: algorithms.serverHostKey,
  });
}

async function getSshDebugLogInfo() {
  let size = 0;
  let exists = false;
  try {
    const stat = await fs.promises.stat(sshDebugLogFilePath);
    exists = stat.isFile();
    size = stat.size;
  } catch {
    exists = false;
  }
  return {
    enabled: isSshDebugLoggingEnabled(),
    path: sshDebugLogFilePath,
    exists,
    size,
  };
}

async function openSshDebugLogDir() {
  if (!electronModule?.shell?.openPath) return { success: false, error: "shell unavailable" };
  try {
    await fs.promises.mkdir(path.dirname(sshDebugLogFilePath), { recursive: true });
    const error = await electronModule.shell.openPath(path.dirname(sshDebugLogFilePath));
    return error ? { success: false, error } : { success: true };
  } catch (err) {
    return { success: false, error: err?.message || String(err) };
  }
}

// Session storage - shared reference passed from main
let sessions = null;
let electronModule = null;
let terminalOutputChannel = null;
let selectZmodemUploadFiles = null;
let selectZmodemDownloadDirectory = null;

// Authentication method cache - remembers successful auth methods per host
// Key format: "username@hostname:port"
// Value: { method: "password" | "publickey" | "publickey-default" }
// Cache persists until auth failure, then cleared to retry all methods
const { createSshAuthMethodCache } = require("./sshAuthMethodCache.cjs");
const authMethodCache = createSshAuthMethodCache();

// Per-session terminal encoding (default: utf-8)
const sessionEncodings = new Map();
// Per-session stateful iconv decoders (keyed by sessionId, value: { stdout, stderr })
const sessionDecoders = new Map();
let _iconv = null;
function getIconv() {
  if (!_iconv) _iconv = require("iconv-lite");
  return _iconv;
}
const { encodeTerminalInput, normalizeTerminalEncoding } = require("./terminalEncoding.cjs");

function getSessionDecoder(sessionId, stream) {
  let decoders = sessionDecoders.get(sessionId);
  if (!decoders) {
    decoders = { stdout: null, stderr: null };
    sessionDecoders.set(sessionId, decoders);
  }
  if (!decoders[stream]) {
    const enc = sessionEncodings.get(sessionId) || "utf-8";
    decoders[stream] = getIconv().getDecoder(enc);
  }
  return decoders[stream];
}

function resetSessionDecoders(sessionId) {
  const enc = sessionEncodings.get(sessionId) || "utf-8";
  const decoders = { stdout: getIconv().getDecoder(enc), stderr: getIconv().getDecoder(enc) };
  sessionDecoders.set(sessionId, decoders);
}

function clearSessionEncodingState(sessionId) {
  if (!sessionId) return;
  sessionEncodings.delete(sessionId);
  sessionDecoders.delete(sessionId);
}

function getAuthCacheKey(username, hostname, port) {
  return `${username}@${hostname}:${port || 22}`;
}

function getCachedAuthMethod(username, hostname, port) {
  const key = getAuthCacheKey(username, hostname, port);
  const cached = authMethodCache.get(key);
  if (cached) {
    log("Using cached auth method", { key, method: cached.method });
    return cached.method;
  }
  return null;
}

function setCachedAuthMethod(username, hostname, port, method) {
  const key = getAuthCacheKey(username, hostname, port);
  log("Caching successful auth method", { key, method });
  authMethodCache.set(key, { method });
}

function clearCachedAuthMethod(username, hostname, port) {
  const key = getAuthCacheKey(username, hostname, port);
  log("Clearing cached auth method", { key });
  authMethodCache.delete(key);
}

const { safeSend } = require("./ipcUtils.cjs");
const { openBoundedForwardOutCallback } = require("./boundedSshChannelOpen.cjs");
const {
  createConnectionRef,
  acquireConnectionRef,
  releaseConnectionRef,
  transferConnectionRef,
  consumePendingShellReconnectRisk,
  markEndpointNoIdlePark,
  findReusableSession,
  findTransportByEndpoint,
  resolveTransportForReuse,
  beginTransportDial,
  waitForTransportDial,
  completeTransportDial,
  failTransportDial,
  buildConnectionReuseEndpoint,
  resolveConnectionKeepalivePolicy,
  normalizeEndpoint,
  discardAllTransports,
} = require("./sshConnectionPool.cjs");

const zmodemOverwritePending = new Map(); // requestId -> (decision) => void

/**
 * Initialize the SSH bridge with dependencies
 */
function init(deps) {
  sessions = deps.sessions;
  electronModule = deps.electronModule;
  terminalOutputChannel = deps.terminalOutputChannel || null;
  selectZmodemUploadFiles = deps.selectZmodemUploadFiles || null;
  selectZmodemDownloadDirectory = deps.selectZmodemDownloadDirectory || null;
  configureTerminalSessionDataEmitter({
    getSession: (sessionId) => sessions?.get(sessionId),
    outputChannel: terminalOutputChannel,
    onSessionActivity: deps.reportOpenedSessionActivity,
  });
}

function openTerminalOutputSession(sessionId, webContents) {
  require("./rendererSessionLifetime.cjs").trackRendererSessionLifetime(
    sessions, sessionId, webContents,
    (event, payload) => require("./terminalBridge.cjs").closeSession(event, payload),
  );
  terminalOutputChannel?.openSession?.(sessionId, webContents);
}

function closeTerminalOutputSession(sessionId) {
  terminalOutputChannel?.closeSession?.(sessionId);
}

/**
 * Connect through a chain of jump hosts
 */
async function connectThroughChain(event, options, jumpHosts, targetHost, targetPort, sessionId, onHostKeyAccepted) {
  const targetConnectionTimeouts = resolveSshConnectionTimeouts(options);
  const sender = event.sender;
  const connections = options?._connectionsRef || [];
  const sshDiagnosticLogger = options?._sshDiagnosticLogger || log;
  const keyboardInteractiveScope = options?._keyboardInteractiveScope || "terminal";
  let currentSocket = null;

  const sendProgress = (hop, total, label, status, error) => {
    if (!sender.isDestroyed()) {
      const address = resolveChainHopAddress(jumpHosts, targetHost, targetPort, hop);
      sender.send("netcatty:chain:progress", { sessionId, hop, total, label, status, error, address });
    }
  };

  try {
    const totalHops = jumpHosts.length;

    // Connect through each jump host
    for (let i = 0; i < jumpHosts.length; i++) {
      const isFirst = i === 0;
      const isLast = i === jumpHosts.length - 1;
      const hopLabel = jumpHosts[i].label || formatChainHopAddress(jumpHosts[i].hostname, jumpHosts[i].port);
      const jump = await resolveJumpHashicorpVaultKey(
        jumpHosts[i],
        vaultLoginHooks((status, error) => sendProgress(i + 1, totalHops + 1, hopLabel, status, error)),
      );

      sendProgress(i + 1, totalHops + 1, hopLabel, 'connecting');

      const SSHClient = getSsh2().Client;
      const conn = new SSHClient();
      if (options?._tunnelRef) {
        options._tunnelRef.pendingConn = conn;
        options._tunnelRef.chainConnections = connections;
      }

      // Per-hop keepalive. Each jump entry already carries its own resolved
      // interval/countMax (see resolveHostKeepalive in domain/host.ts), so
      // a chain with a router as the bastion and a cloud host at the end
      // can have keepalive=0 on the bastion and the cloud-friendly values
      // on the final target — without one stepping on the other. We fall
      // back to the target-call options for backward compat with older
      // serializers that don't populate the per-hop fields yet.
      const hopInterval = jump.keepaliveInterval ?? options.keepaliveInterval ?? 0;
      const hopCountMax = jump.keepaliveCountMax ?? options.keepaliveCountMax ?? 10;
      const hopConnectionTimeouts = resolveSshConnectionTimeouts(jump);
      // Build connection options
      const connOpts = {
        host: jump.hostname,
        port: jump.port || 22,
        username: jump.username || 'root',
        timeout: hopConnectionTimeouts.tcpConnectTimeoutMs,
        // ssh2 starts readyTimeout before TCP connects. The auth-ready timer
        // below starts explicitly from the connection event instead.
        readyTimeout: 0,
        keepaliveInterval: hopInterval > 0 ? hopInterval * 1000 : 0,
        keepaliveCountMax: hopInterval > 0 ? hopCountMax : 0,
        // Enable keyboard-interactive authentication (required for 2FA/MFA)
        tryKeyboard: true,
        // Per-hop algorithm settings. Two distinct semantics:
        //
        // - `legacyAlgorithms` is *append-only* — it widens the offered
        //   list — so falling back to the target's setting when the hop
        //   didn't override is safe and matches the historic chain-wide
        //   behavior (a user with a single old leaf only needs to flip
        //   the toggle on the leaf).
        //
        // - `skipEcdsaHostKey` and `algorithmOverrides` *narrow* the
        //   offered list (the first removes every `ecdsa-sha2-*`, the
        //   second replaces a category outright). Propagating those to
        //   a bastion that doesn't need them can lock the hop to
        //   algorithms it doesn't accept — e.g. an Ed25519-only bastion
        //   would still negotiate while ECDSA was offered, but breaks
        //   when the leaf's ECDSA skip is applied to it. Treat both as
        //   strictly per-host: an unset hop value uses the hop's default
        //   offer, not the leaf's narrower setting.
        algorithms: buildAlgorithms(
          jump.legacyAlgorithms ?? options.legacyAlgorithms,
          {
            skipEcdsaHostKey: jump.skipEcdsaHostKey,
            algorithmOverrides: jump.algorithmOverrides,
          },
        ),
      };
      connOpts.hostVerifier = hostKeyVerifier.createHostVerifier({
        sender,
        sessionId,
        hostname: jump.hostname,
        port: jump.port || 22,
        knownHosts: options.knownHosts,
        verifyHostKeys: jump.verifyHostKeys ?? options.verifyHostKeys,
        bootEpoch: options.bootEpoch,
        onAccepted: onHostKeyAccepted,
      });
      attachSshDebugLogger(connOpts, sshDiagnosticLogger);
      logSshAlgorithms("Jump host", connOpts.algorithms, {
        hostname: jump.hostname,
        port: jump.port || 22,
        legacyAlgorithms: !!(jump.legacyAlgorithms ?? options.legacyAlgorithms),
        skipEcdsaHostKey: !!jump.skipEcdsaHostKey,
        hasAlgorithmOverrides: !!jump.algorithmOverrides,
      }, sshDiagnosticLogger);

      // Auth - support agent (certificate), key, password, and default key fallback
      const hasCertificate =
        typeof jump.certificate === "string" && jump.certificate.trim().length > 0;

      let isJumpFidoSk = looksLikeSkOpenSshMaterial(jump.privateKey)
        || (Array.isArray(jump.agentPublicKeys)
          && jump.agentPublicKeys.some((key) => looksLikeSkOpenSshMaterial(key)))
        || jump.useFidoAgent === true;
      if (!isJumpFidoSk && jump.authMethod !== "password"
        && Array.isArray(jump.identityFilePaths)
        && jump.identityFilePaths.length > 0) {
        try {
          isJumpFidoSk = await identityFilesLookLikeSk(jump.identityFilePaths);
        } catch {
          // ignore
        }
      }
      const forceJumpFidoAgent = isJumpFidoSk && jump.authMethod !== "password";

      // FIDO SK + certificate still needs the agent for hardware signing.
      const systemAuthAgent = (hasCertificate && !forceJumpFidoAgent)
        ? null
        : await prepareSystemSshAgentForAuth({
          ...jump,
          useSshAgent: forceJumpFidoAgent ? true : jump.useSshAgent,
          useFidoAgent: forceJumpFidoAgent || jump.useFidoAgent === true,
          loadIdentityFilesIntoAgent: forceJumpFidoAgent || jump.loadIdentityFilesIntoAgent,
          addKeysToAgent: jump.addKeysToAgent || (forceJumpFidoAgent ? "yes" : jump.addKeysToAgent),
          resolveWebContents: () => {
            try {
              return sender && !sender.isDestroyed?.() ? sender : null;
            } catch {
              return null;
            }
          },
        }, `[Chain] Hop ${i + 1}:`);

      const identityFile = !jump.privateKey && !systemAuthAgent
        ? await loadFirstIdentityFileForAuth({
          sender,
          identityFilePaths: jump.identityFilePaths,
          hostname: hopLabel,
          initialPassphrase: jump.passphrase,
          passphraseSignal: options._passphraseSignal,
          sessionId: options.sessionId,
          bootEpoch: options.bootEpoch,
          logPrefix: `[Chain] Hop ${i + 1}:`,
          onPassphrasePromptShown: () => sendProgress(
            i + 1, totalHops + 1, hopLabel, "auth-attempt", "waiting for user input...",
          ),
          onPassphrasePromptResolved: () => sendProgress(
            i + 1, totalHops + 1, hopLabel, "auth-attempt", "user responded",
          ),
          onLoaded: (loaded) => {
            if (loaded.passphrase) {
              sendProgress(i + 1, totalHops + 1, hopLabel, 'auth-attempt', 'passphrase required');
            }
            console.log(`[Chain] Hop ${i + 1}: loaded identity file ${loaded.keyPath}`);
          },
          onError: (err, keyPath) => {
            console.warn(`[Chain] Hop ${i + 1}: failed to read identity file ${keyPath}:`, err.message);
          },
        })
        : null;
      const inlineKey = jump.privateKey
        && !systemAuthAgent
        && !looksLikeSkOpenSshMaterial(jump.privateKey)
        ? await preparePrivateKeyForAuth({
          sender,
          privateKey: jump.privateKey,
          keyId: jump.keyId,
          keyName: jump.keyId || jump.label || jump.username,
          hostname: hopLabel,
          initialPassphrase: jump.passphrase,
          passphraseSignal: options._passphraseSignal,
          sessionId: options.sessionId,
          bootEpoch: options.bootEpoch,
          logPrefix: `[Chain] Hop ${i + 1}:`,
          onPassphrasePromptShown: () => sendProgress(
            i + 1, totalHops + 1, hopLabel, "auth-attempt", "waiting for user input...",
          ),
          onPassphrasePromptResolved: () => sendProgress(
            i + 1, totalHops + 1, hopLabel, "auth-attempt", "user responded",
          ),
        })
        : null;
      const effectivePrivateKey = inlineKey?.privateKey || identityFile?.privateKey;
      const effectivePassphrase = inlineKey?.passphrase || identityFile?.passphrase;

      let authAgent = null;
      if (systemAuthAgent) {
        connOpts.agent = systemAuthAgent;
        require("./attachFidoAgentRelease.cjs").attachFidoAgentRelease(conn, systemAuthAgent);
      }
      if (hasCertificate && !forceJumpFidoAgent) {
        const NetcattyAgent = getNetcattyAgentCtor();
        authAgent = new NetcattyAgent({
          mode: "certificate",
          webContents: event.sender,
          meta: {
            label: jump.keyId || jump.username || "",
            certificate: jump.certificate,
            privateKey: effectivePrivateKey,
            passphrase: effectivePassphrase,
          },
        });
        connOpts.agent = authAgent;
      } else if (effectivePrivateKey && !forceJumpFidoAgent) {
        connOpts.privateKey = effectivePrivateKey;
        if (effectivePassphrase) {
          connOpts.passphrase = effectivePassphrase;
        } else if (isKeyEncrypted(effectivePrivateKey)) {
          // Key is encrypted but no passphrase provided — prompt the user
          console.log(`[Chain] Hop ${i + 1}: key is encrypted, requesting passphrase`);
          sendProgress(i + 1, totalHops + 1, hopLabel, 'auth-attempt', 'waiting for user input...');
          const keyLabel = jump.label || hopLabel;
          const result = await passphraseHandler.requestPassphrase(
            sender,
            `SSH key for ${keyLabel}`,
            keyLabel,
            hopLabel,
            false,
            {
              signal: options._passphraseSignal,
              sessionId: options.sessionId,
              bootEpoch: options.bootEpoch,
            }
          );
          sendProgress(i + 1, totalHops + 1, hopLabel, 'auth-attempt', 'user responded');
          if (result?.passphrase) {
            connOpts.passphrase = result.passphrase;
          } else {
            // No passphrase (cancelled/skipped/timeout) — remove the encrypted
            // key so buildAuthHandler won't try it and stall auth.
            delete connOpts.privateKey;
            if (result?.cancelled) {
              const { PassphraseCancelledError } = getSshAuthHelper();
              throw new PassphraseCancelledError(hopLabel);
            }
          }
        }
      }

      if (jump.password) connOpts.password = jump.password;

      // Get default keys (either from options if pre-fetched, or fetch them now)
      const defaultKeys = systemAuthAgent && jump.identitiesOnly
        ? []
        : options._defaultKeys || await findAllDefaultPrivateKeys();

      // Build auth handler using shared helper
      // Pass unlocked encrypted keys from options so jump hosts can use them for retry
      const fallbackAgentSocket = jump.useSshAgent === false
        ? null
        : jump.useSshAgent === true
          ? undefined
          : await getAvailableAgentSocket();
      const authConfig = buildAuthHandler({
        authMethod: jump.authMethod,
        requiresMfa: !!jump.requiresMfa,
        privateKey: connOpts.privateKey,
        password: connOpts.password,
        passphrase: connOpts.passphrase,
        agent: connOpts.agent,
        username: connOpts.username,
        logPrefix: `[Chain] Hop ${i + 1}`,
        unlockedEncryptedKeys: systemAuthAgent && jump.identitiesOnly
          ? []
          : options._unlockedEncryptedKeys || [],
        defaultKeys,
        sshAgentSocketOverride: fallbackAgentSocket,
        allowAgentFallback: jump.useSshAgent !== false,
        onAuthAttempt: (method) => {
          sendProgress(i + 1, totalHops + 1, hopLabel, 'auth-attempt', method);
        },
      });
      applyAuthToConnOpts(connOpts, authConfig);
      const hopAuthPhase = authConfig.authPhase || createAuthPhase();

      // If first hop and proxy is configured, connect through proxy
      const hasUsableJumpProxy = hasUsableProxy(jump.proxy);
      const effectiveHopProxy = isFirst ? ((hasUsableJumpProxy ? jump.proxy : null) || options.proxy) : null;
      if (effectiveHopProxy) {
        currentSocket = await createProxySocket(effectiveHopProxy, jump.hostname, jump.port || 22, {
          timeoutMs: hopConnectionTimeouts.tcpConnectTimeoutMs,
          onSocket: (socket) => {
            if (options?._tunnelRef) {
              options._tunnelRef.pendingConn = socket;
              options._tunnelRef.chainConnections = connections;
            }
          },
        });
        if (options?._tunnelRef) {
          options._tunnelRef.pendingConn = null;
          options._tunnelRef.chainConnections = connections;
        }
        connOpts.sock = currentSocket;
        delete connOpts.host;
        delete connOpts.port;
      } else if (!isFirst && currentSocket) {
        // Tunnel through previous hop
        connOpts.sock = currentSocket;
        delete connOpts.host;
        delete connOpts.port;
      }

      // Connect this hop
      await new Promise((resolve, reject) => {
        let settled = false;
        let authReadyTimer = null;
        let authBanner = "";
        const clearAuthReadyTimer = () => {
          if (authReadyTimer) {
            clearTimeout(authReadyTimer);
            authReadyTimer = null;
          }
        };
        conn.once('handshake', () => {
          if (settled) return;
          console.log(`[Chain] Hop ${i + 1}/${totalHops}: ${hopLabel} handshake complete`);
          sendProgress(i + 1, totalHops + 1, hopLabel, 'authenticating');
        });
        conn.once('ready', () => {
          if (settled) return;
          settled = true;
          clearAuthReadyTimer();
          console.log(`[Chain] Hop ${i + 1}/${totalHops}: ${hopLabel} connected`);
          sendProgress(i + 1, totalHops + 1, hopLabel, 'connected');
          if (options?._tunnelRef) {
            options._tunnelRef.pendingConn = null;
            options._tunnelRef.chainConnections = connections;
          }
          resolve();
        });
        conn.on('error', (err) => {
          // ssh2 continues to the next auth method after agent errors.
          if (err.level === 'agent') {
            console.log(`[Chain] Hop ${i + 1} non-fatal agent auth error (will try next method):`, err.message);
            return;
          }
          if (settled) return;
          settled = true;
          clearAuthReadyTimer();
          console.error(`[Chain] Hop ${i + 1}/${totalHops}: ${hopLabel} error:`, err.message);
          sendProgress(i + 1, totalHops + 1, hopLabel, 'error', err.message);
          if (isChainAuthError(err)) {
            err.isJumpHostAuthError = true;
            err.jumpHostIndex = i;
            err.jumpHostLabel = hopLabel;
            err.jumpHostHostname = jump.hostname;
            err.message = `Jump host authentication failed for "${hopLabel}": ${err.message}`;
          }
          reject(err);
        });
        conn.once('timeout', () => {
          if (settled) return;
          settled = true;
          clearAuthReadyTimer();
          console.error(`[Chain] Hop ${i + 1}/${totalHops}: ${hopLabel} timeout`);
          const errMsg = `Connection timeout to ${hopLabel}`;
          sendProgress(i + 1, totalHops + 1, hopLabel, 'error', errMsg);
          try { conn.destroy(); } catch { }
          reject(new Error(errMsg));
        });
        conn.once('close', () => {
          if (settled) return;
          settled = true;
          clearAuthReadyTimer();
          const errMsg = `Connection to ${hopLabel} closed before authentication completed`;
          sendProgress(i + 1, totalHops + 1, hopLabel, 'error', errMsg);
          reject(new Error(errMsg));
        });
        conn.on('banner', (message) => {
          authBanner = String(message || "").trim();
        });
        // Handle keyboard-interactive authentication for jump hosts (2FA/MFA)
        conn.on('keyboard-interactive', createKeyboardInteractiveHandler({
          sender,
          sessionId,
          hostId: jump.hostId,
          hostname: hopLabel,
          password: jump.password,
          totp: jump.totp,
          logPrefix: `[Chain] Hop ${i + 1}/${totalHops}`,
          scope: keyboardInteractiveScope,
          allowSavePassword: options._monitorMode !== true,
          bootEpoch: options.bootEpoch,
          getAuthBanner: () => authBanner,
          shouldSkipAutoFill: () => shouldSkipKiPasswordAutoFill(hopAuthPhase),
          onAutoFill: (kind) => sendProgress(
            i + 1, totalHops + 1, hopLabel, 'auth-attempt',
            kind === 'totp' ? 'using authenticator code' : 'using saved password',
          ),
          onPromptShown: () => sendProgress(
            i + 1, totalHops + 1, hopLabel, 'auth-attempt', 'waiting for user input...',
          ),
          onUserResponded: () => sendProgress(
            i + 1, totalHops + 1, hopLabel, 'auth-attempt', 'user responded',
          ),
        }));
        console.log(`[Chain] Hop ${i + 1}/${totalHops}: Connecting to ${hopLabel}...`);
        conn.once('connect', () => {
          runWhenProxyConnectionReady(conn._sock, () => {
            try { conn._sock?.setTimeout?.(0); } catch { }
            clearAuthReadyTimer();
            authReadyTimer = setTimeout(
              () => conn.emit('timeout'),
              hopConnectionTimeouts.authReadyTimeoutMs,
            );
            authReadyTimer.unref?.();
            sendProgress(i + 1, totalHops + 1, hopLabel, 'tcp-connected');
            enableSshNoDelay(conn);
          });
        });
        if (connOpts.sock) enableTcpNoDelay(connOpts.sock);
        conn.connect(connOpts);
      });

      connections.push(conn);

      // Determine next target
      let nextHost, nextPort, nextConnectionTimeouts;
      if (isLast) {
        // Last jump host, forward to final target
        nextHost = targetHost;
        nextPort = targetPort;
        nextConnectionTimeouts = targetConnectionTimeouts;
      } else {
        // Forward to next jump host
        const nextJump = jumpHosts[i + 1];
        nextHost = nextJump.hostname;
        nextPort = nextJump.port || 22;
        nextConnectionTimeouts = resolveSshConnectionTimeouts(nextJump);
      }

      // Create forward stream to next hop
      console.log(`[Chain] Hop ${i + 1}/${totalHops}: Forwarding from ${hopLabel} to ${nextHost}:${nextPort}...`);
      sendProgress(i + 1, totalHops + 1, hopLabel, 'forwarding');
      currentSocket = await new Promise((resolve, reject) => {
        const forwardTimeoutMs = options?._forwardTimeoutMs
          || nextConnectionTimeouts.tcpConnectTimeoutMs;
        let settled = false;
        const timeout = setTimeout(() => {
          if (settled) return;
          settled = true;
          const errMsg = `Connection timeout from ${hopLabel} to ${nextHost}:${nextPort}`;
          console.error(`[Chain] Hop ${i + 1}/${totalHops}: forwardOut from ${hopLabel} to ${nextHost}:${nextPort} TIMEOUT`);
          sendProgress(i + 1, totalHops + 1, hopLabel, 'error', errMsg);
          try { conn.destroy(); } catch { }
          reject(new Error(errMsg));
        }, forwardTimeoutMs);
        if (!options?._forwardTimeoutMs) timeout.unref?.();
        openBoundedForwardOutCallback(conn, '127.0.0.1', 0, nextHost, nextPort, (err, stream) => {
          if (settled) {
            try { stream?.destroy?.(); } catch { }
            return;
          }
          settled = true;
          clearTimeout(timeout);
          if (err) {
            console.error(`[Chain] Hop ${i + 1}/${totalHops}: forwardOut from ${hopLabel} to ${nextHost}:${nextPort} FAILED:`, err.message);
            reject(err);
            return;
          }
          console.log(`[Chain] Hop ${i + 1}/${totalHops}: forwardOut from ${hopLabel} to ${nextHost}:${nextPort} SUCCESS`);
          // This channel carries the next SSH transport. On target EOF, finish
          // the writable half so ssh2 completes the close handshake and reports
          // the disconnect to the terminal, as it does for a direct TCP socket.
          stream.allowHalfOpen = false;
          resolve(stream);
        });
      });
    }

    // Return the final forwarded stream and all connections for cleanup
    return {
      socket: currentSocket,
      connections,
      sendProgress
    };
  } catch (err) {
    if (options?._tunnelRef) {
      options._tunnelRef.pendingConn = null;
      options._tunnelRef.chainConnections = connections;
    }
    // Cleanup on error
    for (const conn of connections) {
      try { conn.end(); } catch { }
    }
    throw err;
  }
}

/**
 * Start an SSH session
 */
let _startSessionApi = null;
function getStartSessionApi() {
  if (!_startSessionApi) {
    _startSessionApi = getStartSessionMod().createStartSessionApi({
      get sessions() { return sessions; },
      get electronModule() { return electronModule; },
      get SSHClient() { return getSsh2().Client; },
      get sshUtils() { return getSsh2().utils; },
      get NetcattyAgent() { return getNetcattyAgentCtor(); },
      get iconv() { return getIconv(); },
      keyboardInteractiveHandler, passphraseHandler, hostKeyVerifier,
      quoteShellArg,
      fs, path, os, net, crypto, Buffer, process, console, setTimeout, clearTimeout,
      createProxySocket, attachX11Forwarding, createPtyOutputBuffer, sessionLogStreamManager,
      trackSessionIdlePrompt, looksLikeIdleAutoLogout, createZmodemSentry, waitForWritableDrain, enableSshNoDelay, enableTcpNoDelay,
      getSessionDecoder, resetSessionDecoders, sessionEncodings, sessionDecoders, encodeTerminalInput,
      normalizeTerminalEncoding,
      connectThroughChain, getAvailableAgentSocket, getAvailableForwardingAgentSocket, getCachedAuthMethod, setCachedAuthMethod, clearCachedAuthMethod,
      attachSshDebugLogger, logSshAlgorithms, safeSend, zmodemOverwritePending,
      shouldLogSshDebugMessage, log, createSshDiagnosticLogger,
      buildAlgorithms, randomUUID, findDefaultPrivateKey, findAllDefaultPrivateKeys,
      openTerminalOutputSession, closeTerminalOutputSession,
      get selectZmodemUploadFiles() { return selectZmodemUploadFiles; },
      get selectZmodemDownloadDirectory() { return selectZmodemDownloadDirectory; },
      preparePrivateKeyForAuth, loadFirstIdentityFileForAuth, prepareSystemSshAgentForAuth, hasUserConfiguredKey, isPasswordProvided, createKeyboardInteractiveHandler, createOrderedStringAuthHandler, createAuthPhase, markAuthPhasePartialSuccess, canRepeatKeyboardInteractive, shouldSkipKiPasswordAutoFill,
      createConnectionRef, acquireConnectionRef, releaseConnectionRef, transferConnectionRef,
      consumePendingShellReconnectRisk, markEndpointNoIdlePark,
      findReusableSession, findTransportByEndpoint, resolveTransportForReuse, discardAllTransports,
      beginTransportDial, waitForTransportDial, completeTransportDial, failTransportDial,
      buildConnectionReuseEndpoint,
      resolveConnectionKeepalivePolicy,
      normalizeEndpoint,
      get probeReceiveConflicts() { return probeReceiveConflicts; },
      get removeRemoteFiles() { return removeRemoteFiles; },
      get restoreRemoteModes() { return restoreRemoteModes; },
    });
  }
  return _startSessionApi;
}
const startSSHSession = (...args) => getStartSessionApi().startSSHSession(...args);

let _execCommandApi = null;
function getExecCommandApi() {
  if (!_execCommandApi) {
    const { createExecCommandApi } = require("./sshBridge/execCommand.cjs");
    _execCommandApi = createExecCommandApi({
      get SSHClient() { return getSsh2().Client; },
      get NetcattyAgent() { return getNetcattyAgentCtor(); },
      randomUUID, console, setTimeout, clearTimeout, Error,
      findAllDefaultPrivateKeysFromHelper, preparePrivateKeyForAuth, loadIdentityFileForAuth,
      prepareSystemSshAgentForAuth, getAvailableAgentSocket,
      isPassphraseCancelledError, buildAlgorithms, buildAuthHandler, applyAuthToConnOpts,
      createKeyboardInteractiveHandler, shouldSkipKiPasswordAutoFill, resolveSshConnectionTimeouts,
    });
  }
  return _execCommandApi;
}
const execCommand = (...args) => getExecCommandApi().execCommand(...args);

/**
 * Generate SSH key pair
 */
async function generateKeyPair(event, options) {
  const { type, bits, comment } = options;

  try {
    // FIDO2 / security-key types require OpenSSH + libfido2 hardware interaction.
    // Generate via ssh-keygen so the key handle is created on the token.
    if (type === "ED25519-SK" || type === "ECDSA-SK") {
      const { generateFidoSshKeyPair } = require("./fidoSshKeygen.cjs");
      return await generateFidoSshKeyPair({
        type,
        comment: comment || "netcatty-fido-key",
        resident: options?.resident === true,
        verifyRequired: options?.verifyRequired === true,
        resolveWebContents: () => {
          try {
            return event?.sender && !event.sender.isDestroyed?.() ? event.sender : null;
          } catch {
            return null;
          }
        },
      });
    }

    let keyType;
    let keyBits = bits;

    switch (type) {
      case 'ED25519':
        keyType = 'ed25519';
        keyBits = undefined;
        break;
      case 'ECDSA':
        keyType = 'ecdsa';
        keyBits = bits || 256;
        break;
      case 'RSA':
      default:
        keyType = 'rsa';
        keyBits = bits || 4096;
        break;
    }

    const result = getSsh2().utils.generateKeyPairSync(keyType, {
      bits: keyBits,
      comment: comment || 'netcatty-generated-key',
    });

    const privateKey = result.private;
    const publicKey = result.public;

    return {
      success: true,
      privateKey,
      publicKey,
    };
  } catch (err) {
    console.error('Key generation failed:', err);
    return {
      success: false,
      error: err.message || 'Key generation failed',
    };
  }
}

/**
 * Wrapper for SSH session handler to suppress noisy auth error stack traces
 * Auth failures are expected when fallback to password is available
 */
function isAuthFailureMessage(message) {
  const normalized = message?.toLowerCase() || '';
  return normalized.includes('all configured authentication methods failed') ||
    normalized.includes('authentication failed') ||
    normalized.includes('too many authentication failures') ||
    /permission denied\s*\(/.test(normalized) ||
    normalized.includes('no authentication methods available');
}

function isStartAuthError(err) {
  return err?.level === 'client-authentication' ||
    isAuthFailureMessage(err?.message);
}

// Jump hops with HashiCorp Vault enabled get their key fetched in memory
// before auth, the same way the target host does in startSSHSessionWithRetries.
async function resolveJumpHashicorpVaultKey(jump, hooks) {
  if (!jump?.hashicorpVault?.enabled) return jump;
  const privateKey = await hashicorpVault.fetchPrivateKey(jump.hashicorpVault, jump.hostname, jump.username, hooks);
  return { ...jump, privateKey, passphrase: undefined };
}

// An OIDC login opens a browser and can take minutes. Reporting it as a
// progress status lets the UI say what it is waiting for and keeps the TCP
// dial timeout from firing while the user completes the login.
function vaultLoginHooks(sendStatus) {
  return {
    onLoginStart: () => sendStatus("vault-login", "waiting for Vault login..."),
    onLoginEnd: () => sendStatus("vault-login-done"),
  };
}

function targetVaultLoginHooks(event, options, hop) {
  const address = formatChainHopAddress(options.hostname, options.port);
  return vaultLoginHooks((status, error) => safeSend(event.sender, "netcatty:chain:progress", {
    sessionId: options.sessionId,
    hop,
    total: hop,
    label: address,
    status,
    error,
    address,
  }));
}

function isChainAuthError(err) {
  return err?.level === 'client-authentication' ||
    isAuthFailureMessage(err?.message);
}

function canHopUseEncryptedDefaultKeys(hop) {
  if (hop.authMethod === "password" || hop.authMethod === "key" || hop.authMethod === "certificate") {
    return false;
  }
  return !(hop.useSshAgent === true && hop.identitiesOnly === true);
}

function canRetryWithEncryptedDefaultKeys(options) {
  if (options._unlockedEncryptedKeys?.length) return false;
  return canHopUseEncryptedDefaultKeys(options) || (options.jumpHosts || []).some(canHopUseEncryptedDefaultKeys);
}

function resolveFailedAuthHop(options, err) {
  if (!err?.isJumpHostAuthError) return options;
  const jumpHosts = options.jumpHosts || [];
  if (Number.isInteger(err.jumpHostIndex) && err.jumpHostIndex >= 0) {
    return jumpHosts[err.jumpHostIndex] || null;
  }
  const matchingJumps = jumpHosts.filter((jump) => (
    (err.jumpHostHostname && jump.hostname === err.jumpHostHostname)
    || (err.jumpHostLabel && jump.label === err.jumpHostLabel)
  ));
  return matchingJumps.length === 1 ? matchingJumps[0] : null;
}

function canFailedHopRetryWithEncryptedDefaultKeys(options, err) {
  const failedHop = resolveFailedAuthHop(options, err);
  return Boolean(failedHop && canHopUseEncryptedDefaultKeys(failedHop));
}

function isStrictAgentAuthFailure(options, err) {
  if (!err?.isJumpHostAuthError) {
    return options.useSshAgent === true && options.identitiesOnly === true;
  }
  const jumpHosts = options.jumpHosts || [];
  if (Number.isInteger(err.jumpHostIndex) && err.jumpHostIndex >= 0) {
    const failedJump = jumpHosts[err.jumpHostIndex];
    return failedJump?.useSshAgent === true && failedJump.identitiesOnly === true;
  }
  const matchingJumps = jumpHosts.filter((jump) => (
    (err.jumpHostHostname && jump.hostname === err.jumpHostHostname)
    || (err.jumpHostLabel && jump.label === err.jumpHostLabel)
  ));
  const failedJump = matchingJumps.length === 1 ? matchingJumps[0] : undefined;
  return failedJump?.useSshAgent === true && failedJump.identitiesOnly === true;
}

function canReuseExistingSession(options) {
  if (options.reuseTransport === false || !options.sourceSessionId || options.x11Forwarding) return false;
  return Boolean(findReusableSession(sessions, options.sourceSessionId, {
    hostname: options.hostname,
    port: options.port || 22,
    username: options.username || "root",
  }));
}

function sendFinalStartFailureExit(event, options, err) {
  const sessionId = options.sessionId;
  if (!sessionId || event.sender?.isDestroyed?.()) return;
  safeSend(event.sender, "netcatty:exit", {
    sessionId,
    exitCode: 1,
    error: err?.message || String(err),
    reason: "error",
  });
}

async function startSSHSessionWithRetries(event, options, pendingDialState) {
  // HashiCorp Vault key source: the key is fetched in memory per connect and
  // overrides any locally selected key.
  if (options.hashicorpVault?.enabled && !options._hashicorpVaultResolved) {
    const privateKey = await hashicorpVault.fetchPrivateKey(
      options.hashicorpVault,
      options.hostname,
      options.username,
      targetVaultLoginHooks(event, options, (options.jumpHosts?.length || 0) + 1),
    );
    options = { ...options, privateKey, passphrase: undefined, _hashicorpVaultResolved: true };
  }

  let retryableEncryptedKeys = [];
  let loadedRetryableEncryptedKeys = false;
  let shouldSuppressInitialAuthExit = false;
  const canRetryEncryptedDefaults = canRetryWithEncryptedDefaultKeys(options);
  const canRetryKeyboardInteractiveFirst = Boolean(options.password && !options._skipPasswordMethod);
  const mayReuseExistingSession = canRetryEncryptedDefaults && canReuseExistingSession(options);
  const loadRetryableEncryptedKeys = async () => {
    const allKeysWithEncrypted = await findAllDefaultPrivateKeysFromHelper({ includeEncrypted: true });
    retryableEncryptedKeys = allKeysWithEncrypted.filter(k => k.isEncrypted);
    loadedRetryableEncryptedKeys = true;
    return retryableEncryptedKeys;
  };

  if (canRetryEncryptedDefaults && !mayReuseExistingSession) {
    await loadRetryableEncryptedKeys();
    shouldSuppressInitialAuthExit = retryableEncryptedKeys.length > 0 || canRetryKeyboardInteractiveFirst;
  } else if (mayReuseExistingSession) {
    // Let Copy Tab reuse an authenticated transport without waiting on key
    // discovery. If reuse falls back to a fresh connection and auth fails, the
    // catch path below lazily loads encrypted keys before deciding final failure.
    shouldSuppressInitialAuthExit = true;
  } else if (canRetryKeyboardInteractiveFirst) {
    shouldSuppressInitialAuthExit = true;
  }

  try {
    return await startSSHSession(event, {
      ...options,
      _suppressPreShellAuthExit: shouldSuppressInitialAuthExit,
      _pendingDialState: pendingDialState,
      _deferPendingDialFailure: true,
    });
  } catch (err) {
    const isAuthError = isStartAuthError(err);

    // Keys can rotate in Vault. On a target-side publickey rejection, renew the
    // token, re-read the key, and retry once.
    if (
      isAuthError
      && options.hashicorpVault?.enabled
      && !options._hashicorpVaultRefreshed
      && !err?.isJumpHostAuthError
    ) {
      try {
        const privateKey = await hashicorpVault.refreshPrivateKey(
          options.hashicorpVault,
          options.hostname,
          options.username,
          targetVaultLoginHooks(event, options, (options.jumpHosts?.length || 0) + 1),
        );
        log("Vault key refreshed after auth failure; retrying", { hostname: options.hostname });
        return await startSSHSessionWithRetries(event, {
          ...options,
          privateKey,
          passphrase: undefined,
          _hashicorpVaultRefreshed: true,
        }, pendingDialState);
      } catch (refreshErr) {
        console.warn("[SSH] Vault key refresh failed:", refreshErr?.message);
        throw refreshErr;
      }
    }

    // A Vault-backed jump hop may have rotated its key. Renew only that hop,
    // once, then retry the whole connect with the refreshed key.
    const failedJumpIndex = err?.jumpHostIndex;
    const refreshedJumpIndexes = options._hashicorpVaultRefreshedJumpIndexes || [];
    const failedJump = err?.isJumpHostAuthError ? options.jumpHosts?.[failedJumpIndex] : null;
    if (
      isAuthError
      && failedJump?.hashicorpVault?.enabled
      && !refreshedJumpIndexes.includes(failedJumpIndex)
    ) {
      try {
        const failedJumpLabel = failedJump.label || formatChainHopAddress(failedJump.hostname, failedJump.port);
        const privateKey = await hashicorpVault.refreshPrivateKey(
          failedJump.hashicorpVault,
          failedJump.hostname,
          failedJump.username,
          vaultLoginHooks((status, error) => safeSend(event.sender, "netcatty:chain:progress", {
            sessionId: options.sessionId,
            hop: failedJumpIndex + 1,
            total: options.jumpHosts.length + 1,
            label: failedJumpLabel,
            status,
            error,
            address: formatChainHopAddress(failedJump.hostname, failedJump.port),
          })),
        );
        log("Jump host Vault key refreshed after auth failure; retrying", { hostname: failedJump.hostname });
        const jumpHosts = options.jumpHosts.map((jump, index) => (
          index === failedJumpIndex ? { ...jump, privateKey, passphrase: undefined } : jump
        ));
        return await startSSHSessionWithRetries(event, {
          ...options,
          jumpHosts,
          _hashicorpVaultRefreshedJumpIndexes: [...refreshedJumpIndexes, failedJumpIndex],
        }, pendingDialState);
      } catch (refreshErr) {
        console.warn("[SSH] Jump host Vault key refresh failed:", refreshErr?.message);
        throw refreshErr;
      }
    }

    if (isAuthError) {
      let authErrorSource = err;

      if (canRetryKeyboardInteractiveFirst && err.retryKeyboardInteractiveFirst) {
        console.log('[SSH] Password auth removed keyboard-interactive; retrying with keyboard-interactive first...');
        try {
          return await startSSHSession(event, {
            ...options,
            _skipPasswordMethod: true,
            _suppressPreShellAuthExit: shouldSuppressInitialAuthExit,
            _pendingDialState: pendingDialState,
            _deferPendingDialFailure: true,
          });
        } catch (retryErr) {
          const isRetryAuthError = isStartAuthError(retryErr);
          if (isRetryAuthError) {
            authErrorSource = retryErr;
            console.log('[SSH] Keyboard-interactive-first retry failed authentication; checking remaining auth fallbacks...');
          } else {
            const connError = new Error(retryErr.message);
            connError.level = retryErr.level || 'client-socket';
            connError.code = retryErr.code;
            throw connError;
          }
        }
      }

      // Check if there are encrypted default keys we haven't tried yet
      // Only offer retry if no unlocked keys were provided in this attempt
      if (
        canRetryEncryptedDefaults
        && canFailedHopRetryWithEncryptedDefaultKeys(options, authErrorSource)
        && !isStrictAgentAuthFailure(options, authErrorSource)
      ) {
        const encryptedKeys = loadedRetryableEncryptedKeys
          ? retryableEncryptedKeys
          : await loadRetryableEncryptedKeys();

        if (encryptedKeys.length > 0) {
          console.log('[SSH] Auth failed, found encrypted default keys. Requesting passphrases for retry...');

          // Request passphrases from user
          const passphraseResult = await requestPassphrasesForEncryptedKeys(
            event.sender,
            options.hostname,
            {
              signal: options._passphraseSignal,
              sessionId: options.sessionId,
              bootEpoch: options.bootEpoch,
            },
          );

          // If user cancelled, don't retry even if some keys were unlocked
          if (passphraseResult.cancelled) {
            console.log('[SSH] User cancelled passphrase flow, not retrying');
          } else if (passphraseResult.keys.length > 0) {
            console.log('[SSH] User unlocked keys, retrying connection...', {
              count: passphraseResult.keys.length,
              keyNames: passphraseResult.keys.map(k => k.keyName)
            });

            // Retry connection with unlocked keys
            // Wrap in try-catch to ensure consistent error handling for retry failures
            try {
              return await startSSHSession(event, {
                ...options,
                _unlockedEncryptedKeys: passphraseResult.keys,
                _pendingDialState: pendingDialState,
                _deferPendingDialFailure: true,
              });
            } catch (retryErr) {
              // Only purge cached passphrases if the error is specifically
              // a passphrase/key-parsing failure, not a generic auth rejection.
              const retryMsg = (retryErr.message || '').toLowerCase();
              const isPassphraseError = retryMsg.includes('bad passphrase') ||
                retryMsg.includes('integrity check failed') ||
                retryMsg.includes('cannot parse privatekey');
              if (isPassphraseError) {
                try {
                  const failedKeyPaths = passphraseResult.keys.map(k => k.keyPath);
                  event.sender.send('netcatty:passphrase-auth-failed', { keyPaths: failedKeyPaths });
                } catch (_) { /* sender may be destroyed */ }
              }

              // Re-wrap retry errors the same way as initial errors
              const isRetryAuthError = isStartAuthError(retryErr);

              if (isRetryAuthError) {
                const authError = new Error(retryErr.message);
                authError.level = 'client-authentication';
                authError.isAuthError = true;
                if (retryErr.isJumpHostAuthError) {
                  authError.isJumpHostAuthError = true;
                  authError.jumpHostIndex = retryErr.jumpHostIndex;
                  authError.jumpHostLabel = retryErr.jumpHostLabel;
                  authError.jumpHostHostname = retryErr.jumpHostHostname;
                }
                throw authError;
              }
              // Wrap non-auth retry errors as connection errors to prevent crash
              const connError = new Error(retryErr.message);
              connError.level = retryErr.level || 'client-socket';
              connError.code = retryErr.code;
              throw connError;
            }
          } else {
            console.log('[SSH] User did not unlock any keys, not retrying');
          }
        }
      }

      if (shouldSuppressInitialAuthExit) {
        sendFinalStartFailureExit(event, options, authErrorSource);
      }

      // Re-throw with a clean error to avoid Electron printing full stack trace
      // The frontend will handle this as a normal auth failure for fallback
      const authError = new Error(authErrorSource.message);
      authError.level = 'client-authentication';
      authError.isAuthError = true;
      if (authErrorSource.isJumpHostAuthError) {
        authError.isJumpHostAuthError = true;
        authError.jumpHostIndex = authErrorSource.jumpHostIndex;
        authError.jumpHostLabel = authErrorSource.jumpHostLabel;
        authError.jumpHostHostname = authErrorSource.jumpHostHostname;
      }
      throw authError;
    }

    // Non-auth errors (e.g. ECONNRESET, ETIMEDOUT) — wrap in a clean Error
    // so Electron's ipcMain.handle can serialize it back to the renderer
    // instead of it becoming an uncaught exception that crashes the app.
    // See: https://github.com/nicely-gg/netcatty/issues/482
    const connError = new Error(err.message);
    connError.level = err.level || 'client-socket';
    connError.code = err.code;
    throw connError;
  }
}

async function startSSHSessionWrapper(event, options) {
  const pendingDialState = { coordination: null };
  let sourcePinHolder = null;
  let sourceReuseState = options.sourceSessionId && options.reuseTransport !== false
    ? { attempted: false, session: null }
    : null;
  const sessionId = options.sessionId || require("node:crypto").randomUUID();
  const { registerPendingBootAbort, clearPendingBootAbort } = require("./sessionBootEpoch.cjs");
  const passphraseAbortController = registerPendingBootAbort(sessionId, options.bootEpoch);
  if (options.sourceSessionId && options.reuseTransport !== false) {
    const sourceAtRequest = findReusableSession(sessions, options.sourceSessionId);
    if (sourceAtRequest?.connRef) {
      sourcePinHolder = {};
      acquireConnectionRef(sourcePinHolder, sourceAtRequest.connRef);
      sourceReuseState.session = {
        conn: sourceAtRequest.conn,
        connRef: sourceAtRequest.connRef,
        stream: sourceAtRequest.stream,
        _reuseEndpoint: sourceAtRequest._reuseEndpoint,
      };
    }
  }
  try {
    // Main-process UDP Local Network probe (TN3179 discard-port connect) so
    // TCC attributes to Netcatty before the (possibly worker-hosted) SSH dial.
    // See #2663 / #2673. Carry the resolved first-hop address so direct-start
    // annotation (no terminal worker) still sees split-DNS LAN evidence.
    const probeResult = await ensureMacLocalNetworkAccess(options);
    return await startSSHSessionWithRetries(event, {
      ...attachMacLocalNetworkProbeResult(options, probeResult),
      sessionId,
      _passphraseSignal: passphraseAbortController.signal,
      ...(sourceReuseState ? { _sourceReuseState: sourceReuseState } : {}),
    }, pendingDialState);
  } catch (err) {
    if (pendingDialState.coordination) {
      failTransportDial(pendingDialState.coordination, err);
    }
    throw err;
  } finally {
    clearPendingBootAbort(sessionId, passphraseAbortController);
    if (sourcePinHolder) releaseConnectionRef(sourcePinHolder);
  }
}

/**
 * Headless "test connection" for the host editor. Establishes a fresh SSH
 * connection through the same dial/auth/host-key/jump-host/proxy machinery as
 * a terminal session (`startSSHSession`), reports success the moment
 * authentication completes, and tears down without ever opening a shell.
 * Connection reuse and retry wrappers are deliberately skipped so a test is
 * always an honest fresh dial. The renderer consumes `netcatty:test:result`
 * plus the shared `netcatty:chain:progress` / host-key / keyboard-interactive
 * channels.
 */
async function testConnection(event, options) {
  const payload = options && typeof options === "object" ? options : {};
  const sessionId = payload.sessionId || require("node:crypto").randomUUID();
  // Same macOS Local Network preflight as terminal starts (#2663 / #2673):
  // trigger the TCC prompt from the main process and carry the resolved
  // first-hop address so private-LAN / split-DNS failures get annotated.
  const probeResult = await ensureMacLocalNetworkAccess(payload);
  return startSSHSession(event, {
    ...attachMacLocalNetworkProbeResult(payload, probeResult),
    sessionId,
    testMode: true,
    reuseTransport: false,
  });
}

/**
 * Get current working directory from an active SSH session
 * This sends 'pwd' to the existing shell stream and captures the output
 * using unique markers to identify the command output boundaries
 */
/**
 * Return metadata about an already-connected session that was captured at
 * connect time. Currently exposes the SSH server identification string
 * (the `software` portion of the SSH-2.0 banner) so the renderer can
 * classify network devices from the banner without running any additional
 * exec channels.
 */
// Companion stats connection for Mosh sessions (issue #1198). Mosh runs over
// UDP and has no ssh2 connection, so getServerStats cannot open an exec
// channel. This helper lazily establishes a best-effort, non-interactive
// SSH connection reusing the handshake credentials and assigns it to
// session.conn so the existing stats path works unchanged.
const { createSystemKnownHostsApi } = require("./sshBridge/systemKnownHosts.cjs");
// Lets the Mosh stats companion trust a host whose key is already recorded in
// the user's system OpenSSH known_hosts (the trust source the Mosh handshake's
// system `ssh` actually uses), in addition to Netcatty's in-app vault.
const { isHostKeyTrustedBySystem } = createSystemKnownHostsApi({
  fs, path, os, crypto, log,
});

let _moshStatsApi = null;
function getMoshStatsApi() {
  if (!_moshStatsApi) {
    const { createMoshStatsConnectionApi } = require("./sshBridge/moshStatsConnection.cjs");
    _moshStatsApi = createMoshStatsConnectionApi({
      get sessions() { return sessions; },
      get SSHClient() { return getSsh2().Client; },
      get sshUtils() { return getSsh2().utils; },
      get NetcattyAgent() { return getNetcattyAgentCtor(); },
      buildAlgorithms, getSshAgentSocket, prepareSystemSshAgentForAuth,
      readFileNoFollow, expandIdentityFilePath, isAutoFillablePasswordChallenge,
      hostKeyVerifier, isHostKeyTrustedBySystem, log,
    });
  }
  return _moshStatsApi;
}
const ensureMoshStatsConnection = (...args) => getMoshStatsApi().ensureMoshStatsConnection(...args);
const ensureEtStatsConnection = (...args) => getMoshStatsApi().ensureEtStatsConnection(...args);

const measureSshPingLatency = createSshPingLatencyProbe();
let _sessionOpsApi = null;
function getSessionOpsApi() {
  if (!_sessionOpsApi) {
    const { createSessionOpsApi } = require("./sshBridge/sessionOps.cjs");
    _sessionOpsApi = createSessionOpsApi({
      get sessions() { return sessions; },
      get electronModule() { return electronModule; },
      get iconv() { return getIconv(); },
      fs, path, os, exec, randomUUID, Buffer, process, console, setTimeout, clearTimeout,
      getSessionDecoder, resetSessionDecoders, sessionEncodings, normalizeTerminalEncoding,
      safeSend,
      quoteShellArg, log, ensureMoshStatsConnection, ensureEtStatsConnection,
      measureSshPingLatency,
      execOnEtSession: (...args) => require("./terminalBridge.cjs").execOnEtSession(...args),
      getServerStats: undefined,
    });
  }
  return _sessionOpsApi;
}
const getStatsForContext = (...args) => getSessionOpsApi().getStatsForContext(...args);
const getSessionRemoteInfo = (...args) => getSessionOpsApi().getSessionRemoteInfo(...args);
const getSessionDistroInfo = (...args) => getSessionOpsApi().getSessionDistroInfo(...args);
const readRemoteHistory = (...args) => getSessionOpsApi().readRemoteHistory(...args);
const getSessionPwd = (...args) => getSessionOpsApi().getSessionPwd(...args);
const probeReceiveConflicts = (...args) => getSessionOpsApi().probeReceiveConflicts(...args);
const removeRemoteFiles = (...args) => getSessionOpsApi().removeRemoteFiles(...args);
const restoreRemoteModes = (...args) => getSessionOpsApi().restoreRemoteModes(...args);
const listSessionDir = (...args) => getSessionOpsApi().listSessionDir(...args);
const getServerStats = (...args) => getSessionOpsApi().getServerStats(...args);
const setSessionEncoding = (...args) => getSessionOpsApi().setSessionEncoding(...args);

const { createMonitorService } = require("./monitorBridge.cjs");
const monitorService = createMonitorService({ startConnection: startSSHSession, cancelConnection: cancelTestConnection, getStats: getStatsForContext,
  prepareOptions: (options) => require("./sshBridge/startSession.cjs").prepareAgentForwardingOptions(options, getAvailableForwardingAgentSocket),
});
const monitorHandlers = {
  "netcatty:monitor:update": (event, payload) => monitorService.reconcile(event, payload),
  "netcatty:monitor:snapshot": (event, cursor) => monitorService.snapshot(event, cursor),
  "netcatty:monitor:stop-all": () => monitorService.stopAll(),
  "netcatty:monitor:owner-close": (_event, owner) => monitorService.removeOwner(owner),
  "netcatty:monitor:retry": (event, hostId) => monitorService.retry(event, hostId),
};

/**
 * Register IPC handlers for SSH operations
 */
function registerWorkerHandle(ipcMain, terminalWorkerManager, channel) {
  ipcMain.handle(channel, async (event, payload) => {
    // SSH sessions run in utilityProcess; UDP-probe LAN access from the main
    // process first so macOS can show the Local Network privacy alert for
    // the Netcatty app bundle instead of silently denying the helper
    // (#2663 / #2673 / TN3179). Mark the payload so the worker skips a
    // second hold / probe in its own process.
    let workerPayload = payload;
    if (channel === "netcatty:start") {
      const probeResult = await ensureMacLocalNetworkAccess(payload);
      workerPayload = {
        ...attachMacLocalNetworkProbeResult(
          payload && typeof payload === "object" ? payload : {},
          probeResult,
        ),
        _macLocalNetworkMainProbed: true,
      };
    }
    return terminalWorkerManager.request(channel, workerPayload, {
      webContentsId: event?.sender?.id,
    });
  });
}

function registerOwnedAuthResponseHandler(ipcMain, terminalWorkerManager, channel, mainProcessHandler) {
  ipcMain.handle(channel, (event, payload) => {
    if (mainProcessHandler.getRequests().has(payload?.requestId)) {
      return mainProcessHandler.handleResponse(event, payload);
    }
    return terminalWorkerManager.request(channel, payload, {
      webContentsId: event?.sender?.id,
    });
  });
}

function registerHandlers(ipcMain, options = {}) {
  const terminalWorkerManager = options.terminalWorkerManager || null;
  const ensureMacLanAccess = options.ensureMacLocalNetworkAccess || ensureMacLocalNetworkAccess;
  const trackedMonitorOwners = new WeakSet();
  const isWorkerRunning = () => (
    terminalWorkerManager && typeof terminalWorkerManager.isRunning === "function"
      ? terminalWorkerManager.isRunning()
      : Boolean(terminalWorkerManager)
  );
  for (const [channel, handler] of Object.entries(monitorHandlers)) {
    ipcMain.handle(channel, (event, payload) => {
      const owner = event.sender.id;
      if (typeof event.sender.once === "function" && !trackedMonitorOwners.has(event.sender)) {
        trackedMonitorOwners.add(event.sender);
        event.sender.once("destroyed", () => {
          if (terminalWorkerManager) {
            if (!isWorkerRunning()) return;
            void terminalWorkerManager.request("netcatty:monitor:owner-close", owner, { webContentsId: owner }).catch(() => {});
          } else monitorService.removeOwner(owner);
        });
      }
      if (terminalWorkerManager) {
        if (!isWorkerRunning()) {
          if (channel === "netcatty:monitor:update" && (!Array.isArray(payload) || payload.length === 0)) {
            return handler(event, payload);
          }
          if (
            channel === "netcatty:monitor:snapshot"
            || channel === "netcatty:monitor:stop-all"
            || channel === "netcatty:monitor:retry"
            || channel === "netcatty:monitor:owner-close"
          ) {
            return handler(event, payload);
          }
        }
        if (channel === "netcatty:monitor:update" && Array.isArray(payload)) {
          return (async () => {
            // macOS TN3179: probe LAN access from the main process for all SSH and
            // RDP/VNC probe targets before forwarding the demand to utilityProcess.
            const uniqueTargets = new Map();
            const collectTarget = (target) => {
              if (!target || typeof target !== "object") return;
              const firstHop = target.proxy?.host || target.proxy?.hostname
                || target.jumpHosts?.[0]?.hostname
                || target.hostname || target.host || "";
              const key = String(firstHop).trim().toLowerCase();
              if (key && !uniqueTargets.has(key)) {
                uniqueTargets.set(key, target);
              }
            };
            for (const panel of payload) {
              if (!panel || !Array.isArray(panel.hosts)) continue;
              for (const host of panel.hosts) {
                if (host?.options) collectTarget(host.options);
                if (host?.probe) collectTarget(host.probe);
              }
            }
            if (uniqueTargets.size > 0) {
              await Promise.allSettled(
                [...uniqueTargets.values()].map((target) => ensureMacLanAccess(target)),
              );
            }
            const workerPayload = payload.map((panel) => {
              if (!panel || !Array.isArray(panel.hosts)) return panel;
              return {
                ...panel,
                hosts: panel.hosts.map((host) => {
                  if (!host || typeof host !== "object") return host;
                  return {
                    ...host,
                    ...(host.options && typeof host.options === "object"
                      ? { options: { ...host.options, _macLocalNetworkMainProbed: true } }
                      : {}),
                    ...(host.probe && typeof host.probe === "object"
                      ? { probe: { ...host.probe, _macLocalNetworkMainProbed: true } }
                      : {}),
                  };
                }),
              };
            });
            return terminalWorkerManager.request(channel, workerPayload, { webContentsId: owner });
          })();
        }
        return terminalWorkerManager.request(channel, payload, { webContentsId: owner });
      }
      return handler(event, payload);
    });
  }

  if (terminalWorkerManager) {
    [
      "netcatty:start",
      "netcatty:ssh:exec",
      "netcatty:ssh:pwd",
      "netcatty:ssh:remoteInfo",
      "netcatty:ssh:distroInfo",
      "netcatty:ssh:readRemoteHistory",
      "netcatty:ssh:listdir",
      "netcatty:ssh:stats",
      "netcatty:ssh:setEncoding",
    ].forEach((channel) => registerWorkerHandle(ipcMain, terminalWorkerManager, channel));
    registerOwnedAuthResponseHandler(
      ipcMain,
      terminalWorkerManager,
      "netcatty:keyboard-interactive:respond",
      keyboardInteractiveHandler,
    );
    registerOwnedAuthResponseHandler(
      ipcMain,
      terminalWorkerManager,
      "netcatty:passphrase:respond",
      passphraseHandler,
    );
    registerOwnedAuthResponseHandler(
      ipcMain,
      terminalWorkerManager,
      "netcatty:host-key:respond",
      hostKeyVerifier,
    );
    registerOwnedAuthResponseHandler(
      ipcMain,
      terminalWorkerManager,
      "netcatty:fido-prompt:respond",
      fidoPromptHandler,
    );
    ipcMain.on("netcatty:zmodem:overwrite-response", (event, payload) => {
      terminalWorkerManager.send("netcatty:zmodem:overwrite-response", payload, {
        webContentsId: event?.sender?.id,
      });
    });
  } else {
    ipcMain.handle("netcatty:start", options.manageSessionLogRestart === true
      ? sessionLogStreamManager.withSessionLogRestart(startSSHSessionWrapper)
      : startSSHSessionWrapper);
    ipcMain.handle("netcatty:ssh:exec", execCommand);
    ipcMain.handle("netcatty:ssh:pwd", getSessionPwd);
    ipcMain.handle("netcatty:ssh:remoteInfo", getSessionRemoteInfo);
    ipcMain.handle("netcatty:ssh:distroInfo", getSessionDistroInfo);
    ipcMain.handle("netcatty:ssh:readRemoteHistory", readRemoteHistory);
    ipcMain.handle("netcatty:ssh:listdir", listSessionDir);
    ipcMain.handle("netcatty:ssh:stats", getServerStats);
    ipcMain.handle("netcatty:ssh:setEncoding", setSessionEncoding);
    ipcMain.on("netcatty:zmodem:overwrite-response", (_event, payload) => {
      const resolve = zmodemOverwritePending.get(payload?.requestId);
      if (resolve) { zmodemOverwritePending.delete(payload.requestId); resolve(payload); }
    });
    // Register the shared keyboard-interactive response handler
    keyboardInteractiveHandler.registerHandler(ipcMain);
    // Register the passphrase response handler
    passphraseHandler.registerHandler(ipcMain);
    // FIDO2 PIN / touch presence prompts (ssh-sk-helper / ssh-add / ssh-keygen)
    fidoPromptHandler.registerHandler(ipcMain);
    // Register the SSH host key verification response handler
    hostKeyVerifier.registerHandler(ipcMain);
  }
  ipcMain.handle("netcatty:key:generate", generateKeyPair);
  ipcMain.handle("netcatty:test-connection", testConnection);
  ipcMain.handle("netcatty:test-connection:cancel", (_event, sessionId) => cancelTestConnection(sessionId));
  ipcMain.handle("netcatty:sshDebugLog:info", getSshDebugLogInfo);
  ipcMain.handle("netcatty:sshDebugLog:openDir", openSshDebugLogDir);
  ipcMain.handle("netcatty:ssh:check-agent", async (_event, options = {}) => {
    const identityAgent = typeof options === "string" ? options : options.identityAgent;
    if (process.platform === "win32" && !identityAgent) {
      return await checkWindowsSshAgent();
    }
    const socketPath = options?.agentForwarding
      ? await getAvailableForwardingAgentSocket(identityAgent, typeof options === "string" ? {} : options)
      : await getAvailableSystemAgentSocket(identityAgent, typeof options === "string" ? {} : options);
    return {
      running: Boolean(socketPath),
      startupType: socketPath ? "running" : "stopped",
      error: socketPath ? null : "SSH Agent socket not connectable",
    };
  });
  ipcMain.handle("netcatty:ssh:get-default-keys", async () => {
    const sshDir = path.join(os.homedir(), ".ssh");
    const keys = [];
    try {
      const entries = await fs.promises.readdir(sshDir);
      const names = entries.filter(f => SSH_KEY_PATTERN.test(f));
      // Preferred first, then rest alphabetically
      const preferred = PREFERRED_KEY_NAMES.filter(n => names.includes(n));
      const rest = names.filter(n => !PREFERRED_KEY_NAMES.includes(n)).sort();
      for (const name of [...preferred, ...rest]) {
        keys.push({ name, path: path.join(sshDir, name) });
      }
    } catch {
      // ~/.ssh doesn't exist
    }
    return keys;
  });
}

module.exports = {
  init,
  stopAllMonitoring: () => monitorService.stopAll(),
  registerHandlers,
  connectThroughChain,
  buildAlgorithms,
  _resetAlgorithmSupportCacheForTests,
  _appendSshDiagnosticLog: appendSshDiagnosticLog,
  _createSshDiagnosticLogger: createSshDiagnosticLogger,
  _getSshDebugLogFilePath: getSshDebugLogFilePath,
  _setSshDebugLoggingEnabled: setSshDebugLoggingEnabled,
  _shouldLogSshDebugMessage: shouldLogSshDebugMessage,
  // Exposed for the default-key dedupe characterization test (the connect path
  // derives the preferred default key from findAllDefaultPrivateKeys()[0]).
  _findDefaultPrivateKey: findDefaultPrivateKey,
  _findAllDefaultPrivateKeys: findAllDefaultPrivateKeys,
  _isStrictAgentAuthFailure: isStrictAgentAuthFailure,
  _canRetryWithEncryptedDefaultKeys: canRetryWithEncryptedDefaultKeys,
  _canFailedHopRetryWithEncryptedDefaultKeys: canFailedHopRetryWithEncryptedDefaultKeys,
  ensureMoshStatsConnection,
  clearSessionEncodingState,
  _getSessionDecoder: getSessionDecoder,
  _sessionEncodings: sessionEncodings,
  _sessionDecoders: sessionDecoders,
};
