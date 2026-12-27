/* eslint-disable no-undef */

const { getDriver, listBackends } = require("./index.cjs");
const { buildSdkAgentEnv } = require("./env.cjs");
const { createStreamEmitter } = require("./emit.cjs");
const { createAgentFormBroker } = require("./agentFormBroker.cjs");
const { getToolCliStateDir } = require("../../../cli/discoveryPath.cjs");
const tempDirBridge = require("../../tempDirBridge.cjs");
const { realpathSync } = require("node:fs");
const { createHash } = require("node:crypto");
const {
  buildLastKnownCatalogPath,
  readLastKnownCatalogAlias,
  readLastKnownCatalogEntry,
  readLastKnownCatalogStore,
  refreshLastKnownCatalogCurrentId,
  writeLastKnownCatalogAlias,
  writeLastKnownCatalogEntry,
} = require("./modelCatalogLastKnown.cjs");

const buildInjectedMcpServers = (...args) => require("./injectMcp.cjs").buildInjectedMcpServers(...args);
const buildNetcattySkillsOpenCodePathAllowlist = (...args) =>
  require("./netcattySkillsOpenCodePermissions.cjs").buildNetcattySkillsOpenCodePathAllowlist(...args);
const probeCodexAppServer = (...args) => require("../codexAppServer/probe.cjs").probeCodexAppServer(...args);
const getCodexAppServerRuntimeClass = () => require("../codexAppServer/runtime.cjs").CodexAppServerRuntime;
const getOpenCodeServerStartTimeoutMs = () => require("./opencodeDriver.cjs").OPENCODE_SERVER_START_TIMEOUT_MS;
const getCodebuddyDriver = () => require("./codebuddyDriver.cjs");
const getCodebuddySessionManager = () => require("./codebuddySessionManager.cjs").codebuddySessionManager;
function getCodebuddySessionManagerIfLoaded() {
  try {
    const resolved = require.resolve("./codebuddySessionManager.cjs");
    return require.cache[resolved]?.exports?.codebuddySessionManager || null;
  } catch {
    return null;
  }
}

const VALID_BACKENDS = new Set(listBackends());

// Pre-flight model catalog cache. SDK listModels often spawns a CLI/server
// (~1-2s+), so cache per backend+binPath and coalesce in-flight loads.
// Always degrade to [] on error/timeout (the renderer keeps its presets).
// OpenCode is included: catalogs can drift outside Netcatty, but a short TTL
// is far cheaper than spawning a new opencode process on every panel render
// (issue #2184).
const MODEL_CACHE_TTL_MS = 5 * 60 * 1000;
const MODEL_CACHE_MAX_ENTRIES = 32;
const MODEL_CATALOG_MAX_AGE_MS = 12 * 60 * 60 * 1000;
const MODEL_CATALOG_RETRY_MS = 15 * 60 * 1000;
const MODEL_LIST_TIMEOUT_MS = 10000;
// Per-backend overrides for the catalog budget above. MiMo cold-boots a
// dedicated `mimo serve` process for every catalog pull (unlike OpenCode's
// pooled server), so its server start + provider query needs more than the
// shared default.
const MODEL_LIST_TIMEOUT_OVERRIDES_MS = { mimo: 30_000 };
const sdkModelCache = new Map();
const sdkModelInFlight = new Map();
const sdkModelRefreshFailures = new Map();
const sdkModelKeyAliases = new Map();
const cursorCliBinCache = new Map();
const {
  parseSdkSessionIdentity: parseSdkSessionIdentityPayload,
  normalizeSdkRuntime,
  SDK_SESSION_ID_PREFIX,
} = require("../../../shared/sdkSessionIdentity.cjs");
const { isPathLikeCommand } = require("../../../shared/pathLikeCommand.cjs");

function parseSdkSessionIdentity(value) {
  const parsed = parseSdkSessionIdentityPayload(value);
  if (!parsed) return null;
  return {
    sessionId: parsed.id,
    backendKey: parsed.backend,
    binPath: parsed.binPath || "",
    runtime: normalizeSdkRuntime(parsed.runtime),
    authMode: parsed.authMode === "cli-login" ? "cli-login" : parsed.authMode === "api-key" ? "api-key" : "",
    cliMode: parsed.cliMode === "ask" ? "ask" : parsed.cliMode === "agent" ? "agent" : "",
  };
}

/** Resolve Grok dual runtime from explicit ctx / agent env. */
function resolveGrokRuntimeToken(env, explicit) {
  return normalizeSdkRuntime(
    explicit || env?.NETCATTY_GROK_RUNTIME || process.env.NETCATTY_GROK_RUNTIME || "acp",
  );
}

function buildSdkSessionKey(chatSessionId, backendKey, binPath, runtime = "sdk", authMode = "", cliMode = "") {
  return [
    String(chatSessionId || ""),
    String(backendKey || ""),
    String(binPath || ""),
    String(runtime || "sdk"),
    String(authMode || ""),
    String(cliMode || ""),
  ].join("\u0000");
}

function normalizeResumeAuthMode(authMode) {
  return authMode === "cli-login" ? "cli-login" : authMode === "api-key" ? "api-key" : "";
}

function normalizeResumeCliMode(cliMode) {
  return cliMode === "ask" ? "ask" : cliMode === "agent" ? "agent" : "";
}

// Environment that can change an SDK agent's model catalog without changing the
// binary path (especially OpenCode HOME / XDG / config overrides).
const SDK_MODEL_CACHE_ENV_KEYS = [
  "HOME",
  "USERPROFILE",
  "XDG_CONFIG_HOME",
  "CODEX_HOME",
  "CLAUDE_CONFIG_DIR",
  "ANTHROPIC_API_KEY",
  "ANTHROPIC_AUTH_TOKEN",
  // A different endpoint serves a different model list for the same credentials.
  "ANTHROPIC_BASE_URL",
  "CLAUDE_CODE_OAUTH_TOKEN",
  "OPENCODE_BIN",
  "OPENCODE_CONFIG",
  "OPENCODE_CONFIG_DIR",
  "OPENCODE_CONFIG_CONTENT",
  "MIMOCODE_HOME",
  "MIMOCODE_BIN",
  "MIMOCODE_BIN_PATH",
  "MIMOCODE_CONFIG",
  "MIMOCODE_CONFIG_DIR",
  "MIMOCODE_MIMO_ONLY",
  "XDG_DATA_HOME",
  "XDG_CACHE_HOME",
  "CLAUDE_CODE_EXECUTABLE",
  "CODEBUDDY_CODE_PATH",
  // CodeBuddy auth and network environment change which models the CLI can
  // list: two profiles sharing a binary but not credentials must never share
  // a catalog (cross-profile contamination).
  "CODEBUDDY_API_KEY",
  "CODEBUDDY_AUTH_TOKEN",
  "CODEBUDDY_INTERNET_ENVIRONMENT",
  // Grok auth switches between env credentials and the cached `grok login`
  // token without changing the binary, so two accounts sharing one binary
  // must not share a catalog either.
  "XAI_API_KEY",
  // `grok login` credentials live under GROK_CONFIG_DIR (default ~/.grok), so
  // two login profiles that share HOME and the binary need separate catalogs.
  "GROK_CONFIG_DIR",
  "COPILOT_GITHUB_TOKEN",
  "GH_TOKEN",
  "GITHUB_TOKEN",
  "GH_CONFIG_DIR",
  "CURSOR_API_KEY",
];

// Margin subtracted from the outer catalog budget before handing the driver
// an absolute deadline. Small on purpose: the reviewer's cold-boot scenario
// (~20s `mimo serve` readiness + ~9s providers()) already needs ~29s of the
// 30s outer budget, so a larger headroom would re-cap the pair below what
// actually fits. The 1s keeps the inner deadline ahead of the outer
// withTimeout, so an over-budget run fails inside the driver (clean empty
// catalog + server teardown) instead of aborting mid-IPC.
const MODEL_LIST_DEADLINE_HEADROOM_MS = 1_000;

function buildSdkModelEnvHash(env) {
  const envFingerprint = SDK_MODEL_CACHE_ENV_KEYS
    .map((key) => `${key}=${env?.[key] == null ? "" : String(env[key])}`)
    .join("\u0000");
  return createHash("sha256").update(envFingerprint).digest("hex");
}

function buildSdkModelCacheKey(backendKey, binPath, env, runtime = "sdk") {
  const envHash = buildSdkModelEnvHash(env);
  return [String(backendKey || ""), String(binPath || ""), String(runtime || "sdk"), envHash].join("\u0000");
}

function pruneSdkModelCache(cache, {
  now = Date.now(),
  ttlMs = MODEL_CACHE_TTL_MS,
  maxEntries = MODEL_CACHE_MAX_ENTRIES,
} = {}) {
  for (const [key, entry] of cache) {
    if (!entry || now - Number(entry.at || 0) >= ttlMs) cache.delete(key);
  }
  while (cache.size > maxEntries) {
    const oldestKey = cache.keys().next().value;
    if (oldestKey === undefined) break;
    cache.delete(oldestKey);
  }
}

function getSdkModelCacheEntry(cache, key, options) {
  pruneSdkModelCache(cache, options);
  const entry = cache.get(key);
  if (!entry) return null;
  // Map insertion order doubles as the LRU list.
  cache.delete(key);
  cache.set(key, entry);
  return entry;
}

function setSdkModelCacheEntry(cache, key, entry, options) {
  pruneSdkModelCache(cache, options);
  cache.delete(key);
  cache.set(key, entry);
  pruneSdkModelCache(cache, options);
}

function shouldCacheSdkRuntimeModels(_backendKey) {
  return true;
}

/** Resolve the last-known-good catalog file under userData (null if unknown). */
function resolveLastKnownCatalogPath(electronModule) {
  try {
    return buildLastKnownCatalogPath(electronModule?.app?.getPath?.("userData"));
  } catch {
    return null;
  }
}

function normalizeSdkListModelsResult(raw) {
  const rawModels = Array.isArray(raw) ? raw : raw?.models;
  const currentModelId = Array.isArray(raw) ? null : raw?.currentModelId || null;
  const models = Array.isArray(rawModels) ? rawModels.filter((m) => m && m.id) : [];
  return { currentModelId, models };
}

/**
 * Map a persisted last-known-good current id to one the picker can show
 * (visible default, else first remaining model). A persisted id can be absent
 * from the persisted rows: mimo entries written before the auto-channel
 * normalization carry one on the filtered `mimo` provider, and any backend can
 * advertise a default whose provider returned no rows. The picker would show
 * the first row while the send preflight adopted the hidden id, so remap it
 * for every backend. No persisted current id means "use the backend default":
 * keep null.
 */
function remapLastKnownCurrentModelId(lastKnown) {
  if (!lastKnown.currentModelId) return null;
  // An effort-decorated id (grok-4.6/high) is served as is when its base row
  // advertises that level, matching the renderer's modelPresetsContainId; any
  // other suffix stays a dangling id.
  return lastKnown.models.some((model) => model.id === lastKnown.currentModelId
    || (Array.isArray(model.thinkingLevels)
      && model.thinkingLevels.some((level) => `${model.id}/${level}` === lastKnown.currentModelId)))
    ? lastKnown.currentModelId
    : lastKnown.models[0]?.id ?? null;
}

function isFreshModelCatalog(catalog) {
  const fetchedAtMs = Date.parse(catalog?.fetchedAt || "");
  return Number.isFinite(fetchedAtMs) && Date.now() - fetchedAtMs < MODEL_CATALOG_MAX_AGE_MS;
}

/**
 * Fetch a runtime model catalog for one SDK backend. For Codex on the default
 * `sdk` runtime, the codex-sdk exposes no model catalog (its driver always
 * returns []), so fall back to the App Server runtime's live `model/list`
 * catalog — otherwise the picker stays pinned to build-time curated presets
 * and cannot follow the installed CLI (#3496).
 */
async function fetchSdkModelCatalog({
  backendKey,
  codexRuntime,
  driver,
  binPath,
  env,
  abortController,
  cursorAuthMode,
  cursorCliBinPath,
  codexAppServerRuntime: appServerRuntime,
  catalogDeadlineTs,
}) {
  let raw;
  if (codexRuntime === "app-server") {
    raw = await appServerRuntime.listModels({ binPath, env });
  } else {
    raw = await driver.listModels({
      binPath,
      env,
      abortController,
      // Absolute deadline for drivers with multi-phase inner setups (mimo:
      // server readiness + providers query) to share, so the pair can never
      // outrun the outer catalog budget. Drivers without such phases ignore it.
      catalogDeadlineTs,
      cursorAuthMode: backendKey === "cursor" ? cursorAuthMode : undefined,
      cursorCliBinPath: backendKey === "cursor" ? cursorCliBinPath : undefined,
    });
    const sdkCatalog = normalizeSdkListModelsResult(raw);
    if (backendKey === "codex" && sdkCatalog.models.length === 0 && !sdkCatalog.currentModelId) {
      raw = await appServerRuntime.listModels({ binPath, env });
    }
  }
  const { currentModelId, models } = normalizeSdkListModelsResult(raw);
  if (models.length === 0 && !currentModelId) {
    throw new Error("The live model catalog returned no models");
  }
  return raw;
}

function resolveSdkPromptPlacement({
  backendKey,
  turnPrompt,
  contextualPrompt,
  systemContext,
}) {
  const supportsSystemContext = backendKey === "opencode" || backendKey === "mimo" || backendKey === "codebuddy";
  return {
    prompt: supportsSystemContext ? turnPrompt : contextualPrompt,
    systemPrompt: supportsSystemContext ? systemContext : undefined,
  };
}

function deleteSdkSessionKeysForChat(sdkSessionIds, chatSessionId) {
  const prefix = `${String(chatSessionId || "")}\u0000`;
  for (const key of sdkSessionIds.keys()) {
    if (key.startsWith(prefix)) {
      sdkSessionIds.delete(key);
    }
  }
}

/**
 * Cursor CLI --resume is sticky for ask vs agent. When permission mode flips
 * (Observer ↔ Confirm/Auto), drop the inactive mode's in-memory session so a
 * later switch-back cannot revive a stale thread without the intervening turns.
 * Returns true when a sibling key was removed.
 */
function expireSiblingCursorCliModeSessions(sdkSessionIds, {
  chatSessionId,
  backendKey,
  binPath,
  runtime = "sdk",
  authMode = "",
  cliMode = "",
} = {}) {
  const activeCliMode = normalizeResumeCliMode(cliMode);
  if (!activeCliMode || !sdkSessionIds) return false;
  const siblingCliMode = activeCliMode === "ask" ? "agent" : "ask";
  const siblingKey = buildSdkSessionKey(
    chatSessionId,
    backendKey,
    binPath,
    runtime,
    authMode,
    siblingCliMode,
  );
  if (!sdkSessionIds.has(siblingKey)) return false;
  sdkSessionIds.delete(siblingKey);
  return true;
}

/**
 * Grok ACP vs streaming-json sessions must not resume across each other.
 * When the active runtime flips without restarting Netcatty, drop the inactive
 * runtime's in-memory session so a switch-back cannot revive a pre-switch
 * thread and skip renderer history for intervening turns (same idea as Cursor
 * CLI ask/agent isolation).
 */
function expireSiblingGrokRuntimeSessions(sdkSessionIds, {
  chatSessionId,
  backendKey,
  binPath,
  runtime = "acp",
} = {}) {
  if (!sdkSessionIds || backendKey !== "grok") return false;
  const activeRuntime = normalizeSdkRuntime(runtime);
  if (activeRuntime !== "acp" && activeRuntime !== "streaming-json") return false;
  const siblingRuntime = activeRuntime === "acp" ? "streaming-json" : "acp";
  const siblingKey = buildSdkSessionKey(
    chatSessionId,
    backendKey,
    binPath,
    siblingRuntime,
    "",
    "",
  );
  if (!sdkSessionIds.has(siblingKey)) return false;
  sdkSessionIds.delete(siblingKey);
  return true;
}

function resolveSdkResumeSessionId({
  sdkSessionIds,
  sdkSessionKey,
  existingSessionId,
  backendKey,
  binPath,
  runtime = "sdk",
  authMode = "",
  cliMode = "",
  hasConfiguredCommand,
}) {
  const inMemorySessionId = sdkSessionIds.get(sdkSessionKey);
  if (inMemorySessionId) return inMemorySessionId;

  const requestedAuthMode = normalizeResumeAuthMode(authMode);
  const requestedCliMode = normalizeResumeCliMode(cliMode);
  const persisted = parseSdkSessionIdentity(existingSessionId);
  if (persisted) {
    // Legacy identities omit authMode; treat them as api-key so CLI session
    // UUIDs never resume onto the Cursor SDK path after a mode switch.
    const persistedAuthMode = normalizeResumeAuthMode(persisted.authMode) || "api-key";
    const effectiveRequestedAuthMode = requestedAuthMode || "api-key";
    // Cursor CLI ask vs agent sessions must not resume across each other —
    // --resume keeps the original Cursor execution mode sticky.
    if (requestedCliMode) {
      const persistedCliMode = normalizeResumeCliMode(persisted.cliMode);
      if (!persistedCliMode || persistedCliMode !== requestedCliMode) return undefined;
    }
    return persisted.backendKey === backendKey
      && persisted.binPath === String(binPath || "")
      && persisted.runtime === runtime
      && persistedAuthMode === effectiveRequestedAuthMode
      ? persisted.sessionId
      : undefined;
  }

  // Bare legacy IDs are only safe for the SDK/api-key path. CLI login always
  // persists an encoded identity after the first turn.
  if (requestedAuthMode === "cli-login") return undefined;

  return runtime === "sdk" && existingSessionId && !hasConfiguredCommand
    ? existingSessionId
    : undefined;
}

function withTimeout(promise, ms, abortController) {
  let timer;
  const timeout = new Promise((_, reject) => {
    timer = setTimeout(() => {
      const error = new Error(`list-models timed out after ${ms}ms`);
      try { abortController?.abort?.(error); } catch {}
      reject(error);
    }, ms);
  });
  return Promise.race([promise, timeout]).finally(() => clearTimeout(timer));
}

/** Map the renderer-supplied backend value to a registry key. */
function resolveBackendKey(value) {
  const key = String(value || "").trim();
  return VALID_BACKENDS.has(key) ? key : null;
}

function normalizeHistoryMessages(historyMessages) {
  if (!Array.isArray(historyMessages)) return [];
  return historyMessages
    .filter((msg) => msg && (msg.role === "user" || msg.role === "assistant"))
    .map((msg) => ({
      role: msg.role,
      content: String(msg.content || "").trim(),
    }))
    .filter((msg) => msg.content.length > 0);
}

function logCursorApiKeySummary({ requestedAgentEnv, shellEnv, env }) {
  const requestedKey = requestedAgentEnv?.CURSOR_API_KEY;
  const shellKey = shellEnv?.CURSOR_API_KEY;
  const effectiveKey = env?.CURSOR_API_KEY;
  const source = requestedKey
    ? "settings"
    : shellKey
      ? "environment"
      : effectiveKey
        ? "merged-env"
        : "missing";
  console.info("[Cursor SDK] API key summary", {
    source,
    hasEffectiveKey: Boolean(effectiveKey),
  });
}

function resolveRealCliPath(cliPath, realpath = realpathSync) {
  if (!cliPath) return cliPath;
  try { return realpath(cliPath); } catch { return cliPath; }
}

function normalizeConfiguredCommandPath(command, normalizeCliPathForPlatform, { validate = true } = {}) {
  const raw = String(command || "").trim();
  const pathLike = raw.includes("/") || raw.includes("\\") || /^[a-z]:/i.test(raw);
  if (!raw || !pathLike) {
    return null;
  }
  const normalized = typeof normalizeCliPathForPlatform === "function"
    ? normalizeCliPathForPlatform(raw)
    : raw;
  if (!normalized) {
    if (!validate) return raw;
    throw new Error(`Agent CLI path not found: ${raw}`);
  }
  return normalized;
}

class CodebuddyEntryError extends Error {
  constructor(cliPath) {
    super(`Cannot resolve CodeBuddy CLI entry from: ${cliPath}. Check the installation or select its executable.`);
    this.cliPath = cliPath;
  }
}

function resolveConfiguredSdkPath({
  backendKey, configuredPath, realpath,
  resolveClaudeCodeExecutableForSdk,
  resolveCodexExecutableForSdk,
  resolveCodebuddyExecutableForSdk,
}) {
  const realPath = resolveRealCliPath(configuredPath, realpath);
  if (backendKey === "claude" && typeof resolveClaudeCodeExecutableForSdk === "function") {
    return resolveClaudeCodeExecutableForSdk(realPath) || undefined;
  }
  if (backendKey === "codex" && typeof resolveCodexExecutableForSdk === "function") {
    return resolveCodexExecutableForSdk(realPath) || undefined;
  }
  if (backendKey === "codebuddy" && typeof resolveCodebuddyExecutableForSdk === "function") {
    const executable = resolveCodebuddyExecutableForSdk(realPath);
    if (!executable) throw new CodebuddyEntryError(configuredPath);
    return executable;
  }
  return realPath;
}

function resolveSdkBackendBinPath({
  backendKey, configuredCommand, shellEnv, env, resolveCliFromPath, normalizeCliPathForPlatform,
  resolveSdkBinPath, resolveClaudeCodeExecutableForSdk, resolveCodexExecutableForSdk,
  resolveCodebuddyExecutableForSdk, realpath = realpathSync, allowPathProbe = true,
  validateConfiguredPath = true,
}) {
  const configuredPath = normalizeConfiguredCommandPath(
    configuredCommand,
    normalizeCliPathForPlatform,
    { validate: validateConfiguredPath },
  );
  if (configuredPath) {
    return resolveConfiguredSdkPath({
      backendKey,
      configuredPath,
      realpath,
      resolveClaudeCodeExecutableForSdk,
      resolveCodexExecutableForSdk,
      resolveCodebuddyExecutableForSdk,
    });
  }

  const normalizeOptionalEnvPath = (rawValue) => {
    const raw = String(rawValue || "").trim();
    if (!raw) return null;
    const normalized = typeof normalizeCliPathForPlatform === "function"
      ? normalizeCliPathForPlatform(raw)
      : raw;
    return normalized || (!validateConfiguredPath ? raw : null);
  };

  if (backendKey === "codebuddy") {
    const configuredEnvPath = normalizeOptionalEnvPath(env?.CODEBUDDY_CODE_PATH);
    const rawPath = configuredEnvPath || (allowPathProbe ? resolveCliFromPath(backendKey, shellEnv) : null) || undefined;
    if (!rawPath) return undefined;
    const realPath = resolveRealCliPath(rawPath, realpath);
    // On Windows the discovered path is an npm shim (codebuddy.cmd/.ps1) that the
    // Agent SDK can't run through `node`; resolve it to the package's JS entry so
    // it launches like on macOS/Linux. Packaged Netcatty excludes the SDK's
    // bundled CLI, so an unresolvable shim must be reported instead of falling back.
    const sdkPath = typeof resolveCodebuddyExecutableForSdk === "function"
      ? resolveCodebuddyExecutableForSdk(realPath)
      : realPath;
    if (!sdkPath) throw new CodebuddyEntryError(rawPath);
    return sdkPath;
  }
  if (backendKey === "opencode") {
    const configuredEnvPath = normalizeOptionalEnvPath(env?.OPENCODE_BIN);
    const rawPath = configuredEnvPath || (allowPathProbe ? resolveCliFromPath(backendKey, shellEnv) : null) || undefined;
    return rawPath ? resolveRealCliPath(rawPath, realpath) : undefined;
  }
  if (backendKey === "mimo") {
    const configuredEnvPath = normalizeOptionalEnvPath(env?.MIMOCODE_BIN || env?.MIMOCODE_BIN_PATH);
    const rawPath = configuredEnvPath || (allowPathProbe ? resolveCliFromPath(backendKey, shellEnv) : null) || undefined;
    return rawPath ? resolveRealCliPath(rawPath, realpath) : undefined;
  }
  return allowPathProbe ? (resolveSdkBinPath?.(backendKey, shellEnv) || undefined) : undefined;
}

async function resolveSdkBackendBinPathAsync({
  backendKey, shellEnv, resolveCliFromPathAsync, resolveSdkBinPathAsync,
  resolveCodebuddyExecutableForSdk, realpath = realpathSync,
}) {
  if (backendKey === "codebuddy") {
    const rawPath = await resolveCliFromPathAsync?.(backendKey, shellEnv) || undefined;
    if (!rawPath) return undefined;
    const realPath = resolveRealCliPath(rawPath, realpath);
    const sdkPath = typeof resolveCodebuddyExecutableForSdk === "function"
      ? resolveCodebuddyExecutableForSdk(realPath)
      : realPath;
    return sdkPath || undefined;
  }
  if (backendKey === "opencode" || backendKey === "mimo") {
    const rawPath = await resolveCliFromPathAsync?.(backendKey, shellEnv) || undefined;
    return rawPath ? resolveRealCliPath(rawPath, realpath) : undefined;
  }
  return await resolveSdkBinPathAsync?.(backendKey, shellEnv) || undefined;
}

function defaultWriteAttachmentToTemp(attachment) {
  if (attachment?.filePath) return attachment.filePath;
  if (!attachment?.base64Data) return null;
  const fs = require("node:fs");
  const tempDirBridge = require("../../tempDirBridge.cjs");
  const fallbackName = `ai-attachment-${Date.now()}`;
  const target = tempDirBridge.getTempFilePath(attachment.filename || fallbackName);
  fs.writeFileSync(target, Buffer.from(attachment.base64Data, "base64"));
  return target;
}

/**
 * Format renderer history into the shared SDK conversation-context section.
 * Used for normal replay and as a Grok resume-fallback seed (same wording).
 */
function formatSdkHistoryReplaySection(historyMessages) {
  const history = normalizeHistoryMessages(historyMessages);
  if (history.length === 0) return "";
  return [
    "[Conversation context replay: the agent SDK may be starting from a fresh local session, so use these prior turns as context and answer only the latest user request.]",
    ...history.map((msg) => `${msg.role === "assistant" ? "ASSISTANT" : "USER"}: ${msg.content}`),
  ].join("\n");
}

function buildSdkTurnPrompt({
  prompt,
  historyMessages,
  replayHistory,
  attachments,
  toolIntegrationMode,
  writeAttachmentToTemp = defaultWriteAttachmentToTemp,
  onStagedAttachment,
}) {
  const sections = [];
  if (replayHistory) {
    const historySection = formatSdkHistoryReplaySection(historyMessages);
    if (historySection) sections.push(historySection);
  }

  if (Array.isArray(attachments) && attachments.length > 0) {
    const hints = [];
    for (const attachment of attachments) {
      if (!attachment || !attachment.base64Data || !attachment.mediaType) continue;
      try {
        const localPath = writeAttachmentToTemp(attachment);
        if (localPath) {
          const name = attachment.filename || "attachment";
          hints.push(`- "${name}" (${attachment.mediaType}) is saved on the local machine at: ${localPath}`);
          onStagedAttachment?.({
            filename: name,
            mediaType: attachment.mediaType,
            filePath: localPath,
            base64Data: attachment.base64Data || "",
          });
        }
      } catch (err) {
        console.error("[SDK Agent] Failed to stage attachment:", err?.message || err);
      }
    }
    if (hints.length > 0) {
      const attachmentAccessHint = toolIntegrationMode === "skills"
        ? "[If direct local filesystem tools are unavailable, use Netcatty's attachment list/read CLI commands described in the host context.]"
        : "[If local filesystem tools are unavailable, use Netcatty's list_attachments and read_attachment MCP tools to inspect these user-supplied files.]";
      sections.push(
        [
          "[Attached files: these paths are local to the machine running Netcatty, not remote hosts. Inspect them locally if needed.]",
          attachmentAccessHint,
          ...hints,
        ].join("\n"),
      );
    }
  }

  const trimmedPrompt = String(prompt || "");
  return sections.length > 0
    ? `${sections.join("\n\n")}\n\n${trimmedPrompt}`
    : trimmedPrompt;
}

function shouldReplaySdkHistory({
  backendKey,
  codexRuntime,
  resumeSessionId,
  hasInMemorySession,
}) {
  // CodeBuddy, Codex App Server, and Grok ACP resumes restore their own
  // conversation history. Replaying renderer history as well duplicates every
  // prior turn (Grok also re-hydrates via session/load on a fresh agent stdio
  // process each turn).
  if (
    backendKey === "codebuddy"
    || backendKey === "grok"
    || backendKey === "agy"
    || codexRuntime === "app-server"
  ) {
    return !resumeSessionId;
  }
  return !hasInMemorySession;
}

const PRIVATE_RESUME_ERROR = "AI privacy cannot safely resume this agent session. Start a new conversation.";
const PRIVATE_ATTACHMENT_ERROR = "AI privacy does not support direct agent attachments. Remove the attachment before continuing.";

function assertPrivateAttachments(attachments, privacyEnabled) {
  // Every staged file can also be read directly by the agent runtime. Even a
  // text MIME label does not make its raw base64/file payload a protected path.
  if (privacyEnabled && Array.isArray(attachments) && attachments.length > 0) {
    throw new Error(PRIVATE_ATTACHMENT_ERROR);
  }
}

/** Batch discovery while preserving original schema/question identifiers.
 *
 * Each scalar carries its complete key ancestry so credentials.value remains
 * secret. All scalars are inspected together, including earlier unlabelled
 * copies of a later password field. The redacted wrappers are discarded:
 * original routing keys never have to cross the content transformation.
 */
function redactSdkAnswerContent(privacyService, chatSessionId, value) {
  const content = [];
  let nodes = 0;
  const prepare = (entry, keys, depth = 0) => {
    if (++nodes > 100000 || depth > 100) {
      throw new Error("AI privacy could not safely process this value");
    }
    if (Array.isArray(entry)) {
      const children = entry.map((item) => prepare(item, keys, depth + 1));
      return (protectedContent) => children.map((rebuild) => rebuild(protectedContent));
    }
    if (entry && typeof entry === "object") {
      const children = Object.entries(entry).map(([key, item]) => [key, prepare(item, [...keys, key], depth + 1)]);
      return (protectedContent) => Object.fromEntries(children.map(([key, rebuild]) => [key, rebuild(protectedContent)]));
    }
    if (entry === undefined) return () => undefined;
    const index = content.length;
    content.push(keys.reduceRight((nested, key) => ({ [key]: nested }), entry));
    return (protectedContent) => {
      let result = protectedContent[index];
      // Every contextual wrapper has exactly one field. Its possibly masked
      // name is irrelevant; this avoids numeric-key reordering ambiguity too.
      for (let depth = 0; depth < keys.length; depth += 1) {
        result = Object.values(result)[0];
      }
      return result;
    };
  };
  const rebuild = prepare(value, []);
  return rebuild(privacyService.redact(chatSessionId, content));
}

function registerSdkStreamHandlers(ctx) {
  let _privacyService = ctx.aiPrivacyService || null;
  const getPrivacyService = () => (_privacyService ??= require("../../../shared/aiPrivacyService.cjs"));
  const privacyService = {
    checkSession: (...args) => getPrivacyService().checkSession(...args),
    redact: (...args) => getPrivacyService().redact(...args),
    restore: (...args) => getPrivacyService().restore(...args),
  };
  const injectCliEnv = typeof ctx.withCliDiscoveryEnv === "function"
    ? ctx.withCliDiscoveryEnv
    : (env) => env;
  with (ctx) {
    // chatSessionId -> { sessionId } for resume; controller per requestId.
    const sdkActiveStreams = new Map(); // requestId -> AbortController
    const agentForms = createAgentFormBroker();
    const sdkRequestSessions = new Map(); // requestId -> chatSessionId
    const sdkRequestRuntimes = new Map(); // requestId -> { backendKey, codexRuntime }
    const sdkSessionIds = new Map(); // chatSessionId -> last sessionId
    // Native histories outlive the app, but the private reverse map does not.
    // Only native IDs observed in this process under the current chat mapping
    // are eligible for a protected resume.
    const sdkPrivateSessionIds = new Map();
    let _codexAppServerRuntime = null;
    const getCodexAppServerRuntime = () => {
      if (!_codexAppServerRuntime) {
        const CodexAppServerRuntime = getCodexAppServerRuntimeClass();
        _codexAppServerRuntime = new CodexAppServerRuntime({
          appVersion: electronModule?.app?.getVersion?.() || "0.0.0",
          transformUserInputAnswers(answers, context) {
            privacyService.checkSession(context.chatSessionId);
            return redactSdkAnswerContent(privacyService, context.chatSessionId, answers);
          },
          sendInteractionRequest(payload, context) {
            const sender = context?.sender;
            if (!sender || sender.isDestroyed?.()) return false;
            // Native approval arguments must remain exact: accepting them cannot
            // replace the command/path that Codex will actually execute.
            const displayed = { ...payload };
            if (privacyService.checkSession(context.chatSessionId)) {
              const restore = (value) => privacyService.restore(context.chatSessionId, value);
              if (Array.isArray(displayed.questions)) {
                displayed.questions = displayed.questions.map((question) => ({
                  ...question,
                  ...(typeof question.question === "string" ? { question: restore(question.question) } : {}),
                  ...(typeof question.header === "string" ? { header: restore(question.header) } : {}),
                  ...(Array.isArray(question.options) ? {
                    options: question.options.map((option) => ({
                      ...option,
                      ...(typeof option.label === "string" ? { label: restore(option.label) } : {}),
                      ...(typeof option.description === "string" ? { description: restore(option.description) } : {}),
                    })),
                  } : {}),
                }));
              }
            }
            safeSend(sender, "netcatty:ai:codex-app-server:interaction-request", displayed);
            return true;
          },
          sendInteractionCleared(payload, context) {
            const sender = context?.sender;
            if (!sender || sender.isDestroyed?.()) return;
            safeSend(sender, "netcatty:ai:codex-app-server:interaction-cleared", payload);
          },
        });
      }
      return _codexAppServerRuntime;
    };

    ipcMain.handle(
      "netcatty:ai:sdk-agent:stream",
      async (event, payload) => {
        if (!validateSender(event)) return { ok: false, error: "Unauthorized IPC sender" };
        const {
          requestId, chatSessionId, sdkBackend, prompt, cwd,
          model, existingSessionId, toolIntegrationMode,
          defaultTargetSession, userSkillsContext, agentEnv: requestedAgentEnv, agentCommand,
          codexRuntime: requestedCodexRuntime, permissionMode, allowNativeUserQuestions,
          // SDK 0.3.258 advanced options (passed from renderer via sdkAgentAdapter)
          effort, maxTurns, maxBudgetUsd, fallbackModel,
          sandbox, agents, outputFormat, enableFileCheckpointing,
          traceId, parentSpanId, persistSession,
        } = payload;

        const backendKey = resolveBackendKey(sdkBackend);
        const delegatedAgent = mcpServerBridge.isPluginAgentConversation?.(chatSessionId) === true;
        const delegationTag = delegatedAgent ? /^plugin-agent_([0-9a-f-]{36})_/.exec(requestId)?.[1] : undefined;
        if (delegatedAgent && (backendKey !== "claude" || toolIntegrationMode !== "mcp")) {
          throw Error("This backend is not eligible for delegated Agent sessions");
        }
        if (delegatedAgent) {
          mcpServerBridge.assertPluginAgentCaller(chatSessionId, event.sender.id, delegationTag);
          mcpServerBridge.getPluginAgentMcpConfiguration(chatSessionId, delegationTag);
        }
        let delegatedCwd;
        if (delegatedAgent) {
          const nativePath = require("node:path");
          const name = require("node:crypto").createHash("sha256").update(chatSessionId).digest("hex");
          delegatedCwd = nativePath.join(tempDirBridge.getTempDir(), "plugin-agent", name);
          require("node:fs").mkdirSync(delegatedCwd, { recursive: true, mode: 0o700 });
        }
        if (!backendKey) {
          safeSend(event.sender, "netcatty:ai:sdk-agent:error", {
            requestId, error: `Unknown SDK backend: ${sdkBackend}`,
          });
          return { ok: false, error: "Unknown SDK backend" };
        }

        const abortController = new AbortController();
        const detachDelegatedCancellation = delegatedAgent
          ? mcpServerBridge.onPluginAgentRelease(chatSessionId, delegationTag, () => abortController.abort()) : null;
        sdkActiveStreams.set(requestId, abortController);
        sdkRequestSessions.set(requestId, chatSessionId);
        if (delegatedAgent) sdkRequestRuntimes.set(requestId, { backendKey, delegationTag, senderId: event.sender.id });
        mcpServerBridge.setChatSessionCancelled?.(chatSessionId, false);

        let privacyEnabled = false;
        let emitter = createStreamEmitter({ safeSend, sender: event.sender, requestId });
        try {
          privacyEnabled = privacyService.checkSession(chatSessionId);
          if (privacyEnabled) {
            emitter = createStreamEmitter({
              safeSend, sender: event.sender, requestId,
              restoreValue: (value) => privacyService.restore(chatSessionId, value),
            });
          }
          assertPrivateAttachments(payload?.images, privacyEnabled);
          const shellEnv = await getShellEnv();
          const effectiveMode = normalizeToolIntegrationMode(toolIntegrationMode);
          setToolIntegrationMode(effectiveMode);

          // Push terminal session metadata + build injected MCP (mcp mode only).
          const injectedMcpServers = await buildInjectedMcpServers({
            mcpServerBridge,
            chatSessionId,
            toolIntegrationMode: effectiveMode,
            delegationTag,
          });

          // NETCATTY_CLAUDE_SETTINGS is a netcatty marker carrying the claude SDK
          // `settings` option (a settings.json path / inline JSON), NOT a real env
          // var — pull it out so it isn't handed to the agent process as env.
          const normalizedAgentEnv = normalizeAgentEnv(requestedAgentEnv);
          const claudeSettings = normalizedAgentEnv.NETCATTY_CLAUDE_SETTINGS;
          delete normalizedAgentEnv.NETCATTY_CLAUDE_SETTINGS;
          const cursorAuthMode = normalizedAgentEnv.NETCATTY_CURSOR_AUTH_MODE === "cli-login"
            ? "cli-login"
            : "api-key";
          delete normalizedAgentEnv.NETCATTY_CURSOR_AUTH_MODE;
          let cursorCliBinPath = String(normalizedAgentEnv.NETCATTY_CURSOR_CLI_BIN || "").trim() || null;
          delete normalizedAgentEnv.NETCATTY_CURSOR_CLI_BIN;
          if (cursorAuthMode === "cli-login") {
            delete normalizedAgentEnv.CURSOR_API_KEY;
          }

          let env = buildSdkAgentEnv({
            shellEnv,
            requestedAgentEnv: normalizedAgentEnv,
            withCliDiscoveryEnv: (agentEnv) => injectCliEnv(agentEnv, chatSessionId),
            normalizeClaudeCodeExecutableEnv: normalizeClaudeCodeExecutableEnvForSdk,
          });
          if (cursorAuthMode === "cli-login") {
            delete env.CURSOR_API_KEY;
          }
          if (backendKey === "cursor") {
            logCursorApiKeySummary({ requestedAgentEnv: normalizedAgentEnv, shellEnv, env });
          }

          const binPath = resolveSdkBackendBinPath({
            backendKey,
            configuredCommand: agentCommand,
            shellEnv,
            env,
            resolveCliFromPath,
            normalizeCliPathForPlatform,
            resolveSdkBinPath,
            resolveClaudeCodeExecutableForSdk,
            resolveCodexExecutableForSdk,
            resolveCodebuddyExecutableForSdk,
          });
          if (backendKey === "codex") {
            env = addCodexExecutableEnvForSdk(env, binPath);
          }

          if (backendKey === "cursor" && cursorAuthMode === "cli-login") {
            const looksLikeSentinel = !cursorCliBinPath
              || cursorCliBinPath === "cursor"
              || /(?:^|[/\\])cursor$/i.test(cursorCliBinPath);
            if (looksLikeSentinel && typeof probeCursorCliAuth === "function") {
              try {
                const cliAuth = probeCursorCliAuth({ env: shellEnv });
                if (cliAuth?.binPath) cursorCliBinPath = cliAuth.binPath;
              } catch { /* best effort */ }
            }
            if (!cursorCliBinPath) {
              // Only `cursor-agent` — bare `agent` collides with other CLIs (e.g. Grok).
              cursorCliBinPath = await resolveCliFromPathAsync?.("cursor-agent", shellEnv)
                || null;
            }
          }

          const codexRuntime = backendKey === "codex" && requestedCodexRuntime === "app-server"
            ? "app-server"
            : "sdk";
          // Grok ACP vs streaming-json must not share resume identity (like Codex dual runtime).
          const grokRuntime = backendKey === "grok"
            ? resolveGrokRuntimeToken(env, env?.NETCATTY_GROK_RUNTIME)
            : "sdk";
          const sessionRuntime = backendKey === "grok" ? grokRuntime : codexRuntime;
          sdkRequestRuntimes.set(requestId, {
            backendKey,
            ...(delegatedAgent ? { delegationTag, senderId: event.sender.id } : {}),
            codexRuntime,
            grokRuntime,
            sessionRuntime,
            binPath,
            toolIntegrationMode: effectiveMode,
          });

          const hasConfiguredCommand = isPathLikeCommand(agentCommand);
          const sessionBinPath = backendKey === "cursor" && cursorAuthMode === "cli-login"
            ? (cursorCliBinPath || binPath)
            : binPath;
          const cursorSessionAuthMode = backendKey === "cursor" ? cursorAuthMode : "";
          // Cursor CLI --resume keeps ask vs agent sticky; isolate session keys
          // so switching Observer ↔ Confirm/Auto starts a fresh CLI thread.
          const cursorCliMode = backendKey === "cursor" && cursorAuthMode === "cli-login"
            ? (String(permissionMode || "confirm").toLowerCase() === "observer" ? "ask" : "agent")
            : "";
          // Expire the inactive mode first so Obs → Conf → Obs cannot resume the
          // original Ask thread (which would also skip history of Confirm turns).
          if (cursorCliMode) {
            expireSiblingCursorCliModeSessions(sdkSessionIds, {
              chatSessionId,
              backendKey,
              binPath: sessionBinPath,
              runtime: sessionRuntime,
              authMode: cursorSessionAuthMode,
              cliMode: cursorCliMode,
            });
          }
          // ACP ↔ streaming-json: drop the other Grok runtime's in-memory id so
          // switch-back does not resume a pre-switch session without intervening turns.
          if (backendKey === "grok") {
            expireSiblingGrokRuntimeSessions(sdkSessionIds, {
              chatSessionId,
              backendKey,
              binPath: sessionBinPath,
              runtime: sessionRuntime,
            });
          }
          const sdkSessionKey = buildSdkSessionKey(
            chatSessionId,
            backendKey,
            sessionBinPath,
            sessionRuntime,
            cursorSessionAuthMode,
            cursorCliMode,
          );
          const hasInMemorySession = sdkSessionIds.has(sdkSessionKey);
          const resumeSessionId = resolveSdkResumeSessionId({
            sdkSessionIds,
            sdkSessionKey,
            existingSessionId,
            backendKey,
            binPath: sessionBinPath,
            runtime: sessionRuntime,
            authMode: cursorSessionAuthMode,
            cliMode: cursorCliMode,
            hasConfiguredCommand,
          });
          if (privacyEnabled && resumeSessionId
            && sdkPrivateSessionIds.get(sdkSessionKey) !== resumeSessionId) {
            throw new Error(PRIVATE_RESUME_ERROR);
          }
          const stagedAttachments = [];
          const replayHistory = shouldReplaySdkHistory({
            backendKey,
            codexRuntime,
            resumeSessionId,
            hasInMemorySession,
          });
          const turnPrompt = buildSdkTurnPrompt({
            prompt,
            historyMessages: payload?.historyMessages,
            replayHistory,
            attachments: payload?.images,
            toolIntegrationMode: effectiveMode,
            onStagedAttachment: (attachment) => stagedAttachments.push(attachment),
          });
          // Grok and Antigravity ACP may fall back to session/new when resume/load
          // fails; keep a history seed so that path is not history-less (#2666).
          const historySeed = (backendKey === "grok" || backendKey === "agy") && resumeSessionId && !replayHistory
            ? formatSdkHistoryReplaySection(payload?.historyMessages)
            : "";
          mcpServerBridge.updateAttachmentMetadata?.(stagedAttachments, chatSessionId);

          const systemContext = buildExternalAgentSystemContext({
            mode: effectiveMode,
            chatSessionId,
            defaultTargetSession,
            userSkillsContext,
          });
          const contextualPrompt = buildExternalAgentContextualPrompt({
            mode: effectiveMode,
            prompt: turnPrompt,
            chatSessionId,
            defaultTargetSession,
            userSkillsContext,
          });

          const driver = getDriver(backendKey);
          const driverEmitter = {
            ...emitter,
            sessionId(sessionId) {
              if (sessionId) {
                // Record before turn completion so Stop cannot lose the native
                // ID or its private-history provenance.
                sdkSessionIds.set(sdkSessionKey, sessionId);
                if (privacyEnabled) sdkPrivateSessionIds.set(sdkSessionKey, sessionId);
                emitter.emitEvent({
                  type: "session-id",
                  sessionId,
                  sdkBackend: backendKey,
                  binPath: sessionBinPath || "",
                  runtime: sessionRuntime,
                  ...(cursorSessionAuthMode ? { authMode: cursorSessionAuthMode } : {}),
                  ...(cursorCliMode ? { cliMode: cursorCliMode } : {}),
                });
              }
            },
          };
          const skillsPathAllowlist = effectiveMode === "skills" && (backendKey === "opencode" || backendKey === "mimo")
            ? buildNetcattySkillsOpenCodePathAllowlist({
              launcherPath: NETCATTY_TOOL_LAUNCHER_PATH,
              cliScriptPath: NETCATTY_TOOL_CLI_PATH,
              skillPath: NETCATTY_TOOL_SKILL_PATH,
              discoveryFilePath: cliDiscoveryFilePath || undefined,
              cliStateDir: cliDiscoveryFilePath
                ? undefined
                : getToolCliStateDir({ userDataDir: electronModule?.getPath?.("userData") }),
              runtimeBinaryPath: process.execPath,
              tempDir: tempDirBridge.getTempDir(),
              extraFilePaths: stagedAttachments
                .map((attachment) => attachment?.filePath)
                .filter(Boolean),
            })
            : undefined;
          const promptPlacement = resolveSdkPromptPlacement({
            backendKey,
            turnPrompt,
            contextualPrompt,
            systemContext,
          });
          // Environment/MCP initialization awaited above. A privacy toggle
          // during that work must not send a prompt under the old policy.
          privacyService.checkSession(chatSessionId);
          let protectedHistorySeed = historySeed;
          let protectedAgents = agents;
          if (privacyEnabled) {
            // Discover secrets across every semantic prompt surface before
            // masking any of them. A password defined only in the system
            // context must also protect its earlier bare copy in user text.
            const semanticText = [promptPlacement.prompt, promptPlacement.systemPrompt || "", historySeed];
            const agentFields = [];
            if (agents && typeof agents === "object" && !Array.isArray(agents)) {
              protectedAgents = Object.fromEntries(Object.entries(agents).map(([name, definition]) => {
                if (!definition || typeof definition !== "object") return [name, definition];
                const protectedDefinition = { ...definition };
                for (const field of ["prompt", "description"]) {
                  if (typeof definition[field] !== "string") continue;
                  agentFields.push({ target: protectedDefinition, field, index: semanticText.length });
                  semanticText.push(definition[field]);
                }
                return [name, protectedDefinition];
              }));
            }
            const protectedText = privacyService.redact(chatSessionId, semanticText);
            promptPlacement.prompt = protectedText[0];
            if (promptPlacement.systemPrompt !== undefined) promptPlacement.systemPrompt = protectedText[1];
            protectedHistorySeed = protectedText[2];
            for (const { target, field, index } of agentFields) target[field] = protectedText[index];
          }
          const commonTurnContext = {
            requestId,
            chatSessionId,
            // Drivers recheck after their own asynchronous startup, at the
            // final Netcatty-owned prompt handoff (including disabled turns).
            assertSessionValid: () => {
              if (delegatedAgent) mcpServerBridge.assertPluginAgentCaller(chatSessionId, event.sender.id, delegationTag);
              abortController.signal.throwIfAborted();
              return privacyService.checkSession(chatSessionId);
            },
            delegatedAgent,
            ...promptPlacement,
            cwd: delegatedCwd || cwd || process.cwd(),
            model: model || undefined,
            permissionMode: permissionMode || "confirm",
            allowNativeUserQuestions: !delegatedAgent && allowNativeUserQuestions === true,
            env,
            binPath,
            cursorAuthMode: backendKey === "cursor" ? cursorAuthMode : undefined,
            cursorCliBinPath: backendKey === "cursor" ? cursorCliBinPath : undefined,
            grokRuntime: backendKey === "grok" ? grokRuntime : undefined,
            chooseGrokMode: backendKey === "grok" && payload.chooseGrokMode === true,
            historySeed: backendKey === "grok" || backendKey === "agy" ? protectedHistorySeed : undefined,
            getTempDir: () => tempDirBridge.getTempDir(),
            injectedMcpServers,
            claudeSettings,
            toolIntegrationMode: effectiveMode,
            skillsCliCommandPrefix: effectiveMode === "skills"
              ? getSkillsCliInvocation().commandPrefix
              : undefined,
            skillsPathAllowlist,
            emitter: driverEmitter,
            requestUserForm: delegatedAgent ? undefined : (form, signal, validateContent) => agentForms.request(form, {
              chatSessionId, signal, sender: event.sender, emitter: driverEmitter, validateContent,
            }),
            signal: abortController.signal,
            abortController,
            resumeSessionId,
            resumeThreadId: resumeSessionId,
            attachments: stagedAttachments,
            sender: event.sender,
            // Approval channel for codebuddy canUseTool permission handler:
            // when the CLI hits a security restriction, route the decision
            // through the renderer approval UI instead of throwing an error.
            requestApprovalFromRenderer: (toolName, args, approvalChatId, approvalContext) => {
              if (privacyEnabled && approvalContext?.interactionKind === "plan-review") {
                // Display only; the Grok response still carries just the decision.
                args = { ...args, plan: privacyService.restore(chatSessionId, args.plan) };
              }
              return mcpServerBridge.requestApprovalFromRenderer?.(toolName, args, approvalChatId, approvalContext);
            },
            clearPendingApprovals: mcpServerBridge.clearPendingApprovals,
            // SDK 0.3.258 advanced options
            effort: effort || undefined,
            maxTurns: maxTurns || undefined,
            maxBudgetUsd: maxBudgetUsd || undefined,
            fallbackModel: fallbackModel || undefined,
            sandbox: sandbox || undefined,
            agents: protectedAgents || undefined,
            outputFormat: outputFormat || undefined,
            enableFileCheckpointing: enableFileCheckpointing != null ? enableFileCheckpointing : undefined,
            traceId: traceId || undefined,
            parentSpanId: parentSpanId || undefined,
            persistSession: persistSession != null ? persistSession : undefined,
          };
          const result = codexRuntime === "app-server"
            ? await getCodexAppServerRuntime().runTurn(commonTurnContext)
            : await driver.runTurn(commonTurnContext);

          // Persist any new session id for resume on the next turn.
          const newSessionId = result?.sessionId || result?.threadId;
          if (newSessionId) {
            sdkSessionIds.set(sdkSessionKey, newSessionId);
            if (privacyEnabled) sdkPrivateSessionIds.set(sdkSessionKey, newSessionId);
          }

          return { ok: true };
        } catch (err) {
          emitter.emitError(err?.message || String(err));
          return { ok: false, error: err?.message || String(err) };
        } finally {
          detachDelegatedCancellation?.();
          sdkActiveStreams.delete(requestId);
          sdkRequestSessions.delete(requestId);
          sdkRequestRuntimes.delete(requestId);
        }
      },
    );

    ipcMain.handle("netcatty:ai:sdk-agent:list-models", async (event, payload) => {
      if (!validateSender(event)) return { ok: false, error: "Unauthorized IPC sender" };
      const { sdkBackend, agentEnv: requestedAgentEnv, agentCommand, codexRuntime: requestedCodexRuntime } = payload || {};
      // Manual refresh (retry banner / picker refresh button) must always go
      // live; automatic loads follow the LKG-first policy below.
      const force = payload?.force === true;
      const cacheOnly = payload?.cacheOnly === true;
      const backendKey = resolveBackendKey(sdkBackend);
      if (!backendKey) return { ok: false, error: `Unknown SDK backend: ${sdkBackend}` };

      try {
        const driver = getDriver(backendKey);
        if (typeof driver.listModels !== "function") {
          return { ok: true, currentModelId: null, models: [] };
        }
        const shellEnv = await getShellEnv();
        const normalizedAgentEnv = { ...(normalizeAgentEnv(requestedAgentEnv) || {}) };
        const cursorAuthMode = normalizedAgentEnv.NETCATTY_CURSOR_AUTH_MODE === "cli-login"
          ? "cli-login"
          : "api-key";
        delete normalizedAgentEnv.NETCATTY_CURSOR_AUTH_MODE;
        let cursorCliBinPath = String(normalizedAgentEnv.NETCATTY_CURSOR_CLI_BIN || "").trim() || null;
        delete normalizedAgentEnv.NETCATTY_CURSOR_CLI_BIN;
        if (cursorAuthMode === "cli-login") {
          delete normalizedAgentEnv.CURSOR_API_KEY;
        }
        const env = buildSdkAgentEnv({
          shellEnv,
          requestedAgentEnv: normalizedAgentEnv,
          withCliDiscoveryEnv,
          normalizeClaudeCodeExecutableEnv: normalizeClaudeCodeExecutableEnvForSdk,
        });
        if (cursorAuthMode === "cli-login") {
          delete env.CURSOR_API_KEY;
        }
        let configuredPathError = null;
        if (!cacheOnly) {
          try {
            normalizeConfiguredCommandPath(agentCommand, normalizeCliPathForPlatform, { validate: true });
          } catch (err) {
            configuredPathError = err;
          }
        }
        const resolveCatalogBinPath = (probe) => {
          try {
            return resolveSdkBackendBinPath({
              backendKey,
              configuredCommand: agentCommand,
              shellEnv,
              env,
              resolveCliFromPath,
              normalizeCliPathForPlatform,
              resolveSdkBinPath,
              resolveClaudeCodeExecutableForSdk,
              resolveCodexExecutableForSdk,
              resolveCodebuddyExecutableForSdk,
              allowPathProbe: probe,
              validateConfiguredPath: probe,
            });
          } catch (err) {
            if (!(err instanceof CodebuddyEntryError)) throw err;
            // Keep the shim identity for cache lookup. Only a live probe can
            // reject the launch, after trying the persisted catalog alias.
            if (probe) configuredPathError = err;
            return err.cliPath;
          }
        };
        const explicitBinPath = resolveCatalogBinPath(false);
        const binPath = cacheOnly || configuredPathError ? explicitBinPath : resolveCatalogBinPath(true);
        const codexRuntime = backendKey === "codex" && requestedCodexRuntime === "app-server"
          ? "app-server"
          : "sdk";
        const runtimeKey = `${codexRuntime}:${cursorAuthMode}`;
        const shouldCacheModels = shouldCacheSdkRuntimeModels(backendKey);
        const lastKnownPath = resolveLastKnownCatalogPath(electronModule);
        const initialCursorCliBinPath = cursorCliBinPath;
        const isCursorCliLoginSentinel = backendKey === "cursor"
          && cursorAuthMode === "cli-login"
          && (!cursorCliBinPath
            || cursorCliBinPath === "cursor"
            || /(?:^|[/\\])cursor$/i.test(cursorCliBinPath));
        const rawConfiguredCommand = String(agentCommand || "").trim();
        const hasConfiguredPathLikeCommand = Boolean(
          rawConfiguredCommand
          && (rawConfiguredCommand.includes("/") || rawConfiguredCommand.includes("\\") || /^[a-z]:/i.test(rawConfiguredCommand)),
        );
        const rawEnvBinPath = !hasConfiguredPathLikeCommand
          ? (backendKey === "codebuddy"
            ? String(env?.CODEBUDDY_CODE_PATH || "").trim()
            : backendKey === "opencode"
              ? String(env?.OPENCODE_BIN || "").trim()
              : backendKey === "mimo"
                ? String(env?.MIMOCODE_BIN || env?.MIMOCODE_BIN_PATH || "").trim()
                : "")
          : "";
        const needsResolvedKeyAlias = isCursorCliLoginSentinel
          || !explicitBinPath
          || hasConfiguredPathLikeCommand
          || Boolean(rawEnvBinPath);
        const pathHash = needsResolvedKeyAlias
          ? createHash("sha256").update(String(shellEnv?.PATH || "")).digest("hex")
          : null;
        const aliasKey = needsResolvedKeyAlias
          ? buildSdkModelCacheKey(
            backendKey,
            hasConfiguredPathLikeCommand && !isCursorCliLoginSentinel
              ? `alias:configured:${rawConfiguredCommand}`
              : rawEnvBinPath && !isCursorCliLoginSentinel
                ? `alias:env-bin:${rawEnvBinPath}`
                : `alias:${rawConfiguredCommand}:${String(initialCursorCliBinPath || "")}:${pathHash}`,
            env,
            runtimeKey,
          )
          : null;
        const recordResolvedKeyAlias = (targetKey) => {
          if (!aliasKey || !targetKey || targetKey === aliasKey) return;
          setSdkModelCacheEntry(sdkModelKeyAliases, aliasKey, {
            at: Date.now(),
            targetKey,
          }, { ttlMs: MODEL_CATALOG_MAX_AGE_MS });
          writeLastKnownCatalogAlias(lastKnownPath, aliasKey, targetKey);
        };
        const cursorBinCacheKey = isCursorCliLoginSentinel
          ? createHash("sha256").update([
            String(shellEnv?.PATH || ""),
            String(shellEnv?.HOME || ""),
            String(shellEnv?.USERPROFILE || ""),
            String(initialCursorCliBinPath || ""),
          ].join("\u0000")).digest("hex")
          : null;
        if (isCursorCliLoginSentinel && !force) {
          const cachedCursorBin = getSdkModelCacheEntry(cursorCliBinCache, cursorBinCacheKey, {
            ttlMs: MODEL_CATALOG_MAX_AGE_MS,
          });
          if (cachedCursorBin?.binPath) {
            cursorCliBinPath = cachedCursorBin.binPath;
          }
        }
        // claude/copilot/opencode enumerate models via the SDK; codex's sdk
        // driver returns [] and falls back to the App Server catalog (see
        // fetchSdkModelCatalog). Cache + in-flight coalescing avoid spawn
        // storms (#2184).
        const buildCacheKey = () => buildSdkModelCacheKey(
          backendKey,
          cursorAuthMode === "cli-login" ? (cursorCliBinPath || binPath) : binPath,
          env,
          runtimeKey,
        );
        const tryServeCachedCatalog = (key) => {
          const cached = !force && shouldCacheModels ? getSdkModelCacheEntry(sdkModelCache, key) : null;
          if (cached) {
            // A cache hit replays the live fetch that populated the entry, so it
            // keeps the live provenance (and the original fetchedAt).
            return {
              value: {
                ok: true,
                currentModelId: cached.currentModelId || null,
                models: cached.models,
                ...(cached.fetchedAt ? { source: "live", fetchedAt: cached.fetchedAt } : {}),
              },
            };
          }

          // In-flight entries are live fetches, so forced refreshes can share
          // them without replaying either memory or persisted cache results.
          const existing = sdkModelInFlight.get(key);
          if (existing && !cacheOnly) return { promise: existing };

          // Normal loads reuse a fresh catalog and revalidate stale ones on use.
          // A failed revalidation is briefly cached to avoid repeat queries when
          // switching panels; manual refresh bypasses the retry interval.
          if (!force || cacheOnly) {
            const failedRefresh = getSdkModelCacheEntry(sdkModelRefreshFailures, key, {
              ttlMs: MODEL_CATALOG_RETRY_MS,
            });
            if (failedRefresh) return { value: failedRefresh.result };

            const lastKnown = readLastKnownCatalogEntry(lastKnownPath, key);
            if (lastKnown && (cacheOnly || isFreshModelCatalog(lastKnown))) {
              console.debug(
                `[sdk] list-models(${backendKey}) serving last-known-good catalog from ${lastKnown.fetchedAt} without a live fetch`,
              );
              return {
                value: {
                  ok: true,
                  currentModelId: remapLastKnownCurrentModelId(lastKnown),
                  models: lastKnown.models,
                  source: "last-known-good",
                  fetchedAt: lastKnown.fetchedAt,
                },
              };
            }
          }
          return null;
        };

        const resolveAliasedKey = () => {
          if (!aliasKey) return null;
          return getSdkModelCacheEntry(sdkModelKeyAliases, aliasKey, {
            ttlMs: MODEL_CATALOG_MAX_AGE_MS,
          })?.targetKey || readLastKnownCatalogAlias(lastKnownPath, aliasKey);
        };
        const cacheCursorBinFromKey = (targetKey) => {
          if (!isCursorCliLoginSentinel || !cursorBinCacheKey || !targetKey) return;
          const resolvedBin = targetKey.split("\u0000")[1] || "";
          if (!resolvedBin || resolvedBin === "cursor" || /(?:^|[/\\])cursor$/i.test(resolvedBin)) return;
          setSdkModelCacheEntry(cursorCliBinCache, cursorBinCacheKey, {
            at: Date.now(),
            binPath: resolvedBin,
          }, { ttlMs: MODEL_CATALOG_MAX_AGE_MS });
        };

        if (cacheOnly) {
          const aliasedKey = resolveAliasedKey();
          if (aliasedKey) {
            const aliasedImmediate = tryServeCachedCatalog(aliasedKey);
            if (aliasedImmediate) {
              if (aliasedImmediate.value?.source === "live" || isFreshModelCatalog(aliasedImmediate.value)) {
                cacheCursorBinFromKey(aliasedKey);
              }
              return aliasedImmediate.value;
            }
          }
          const exactKey = buildCacheKey();
          const exactImmediate = tryServeCachedCatalog(exactKey);
          if (exactImmediate) return exactImmediate.value;
          // Backward-compatible exact lookup for pre-alias v1 stores: only when
          // persisted entries exist for this backend+runtime, resolve the
          // executable asynchronously (never blocking on sync PATH lookup and
          // never spawning Cursor status probes) and match only its exact key.
          if (isCursorCliLoginSentinel || !explicitBinPath) {
            const hasStoredEntriesForBackend = Object.keys(readLastKnownCatalogStore(lastKnownPath)).some((key) => {
              const parts = key.split("\u0000");
              return parts.length === 4 && parts[0] === backendKey && parts[2] === runtimeKey;
            });
            if (hasStoredEntriesForBackend) {
              const asyncBinPath = isCursorCliLoginSentinel
                ? await resolveCliFromPathAsync?.("cursor-agent", shellEnv) || null
                : await resolveSdkBackendBinPathAsync({
                  backendKey,
                  shellEnv,
                  resolveCliFromPathAsync: typeof resolveCliFromPathAsync === "function" ? resolveCliFromPathAsync : undefined,
                  resolveSdkBinPathAsync: typeof resolveSdkBinPathAsync === "function" ? resolveSdkBinPathAsync : undefined,
                  resolveCodebuddyExecutableForSdk,
                });
              if (asyncBinPath) {
                const asyncKey = buildSdkModelCacheKey(backendKey, asyncBinPath, env, runtimeKey);
                const asyncImmediate = tryServeCachedCatalog(asyncKey);
                if (asyncImmediate) {
                  if (asyncImmediate.value?.source === "live" || isFreshModelCatalog(asyncImmediate.value)) {
                    cacheCursorBinFromKey(asyncKey);
                  }
                  recordResolvedKeyAlias(asyncKey);
                  return asyncImmediate.value;
                }
              }
            }
          }
          return { ok: true, currentModelId: null, models: [] };
        }

        let cacheKey = (!binPath && !isCursorCliLoginSentinel)
          ? (resolveAliasedKey() || buildCacheKey())
          : buildCacheKey();
        if (configuredPathError) {
          const fallbackKey = resolveAliasedKey() || cacheKey;
          const fallbackImmediate = tryServeCachedCatalog(fallbackKey);
          if (fallbackImmediate) {
            const result = fallbackImmediate.promise ? await fallbackImmediate.promise : fallbackImmediate.value;
            recordResolvedKeyAlias(fallbackKey);
            return result;
          }
          const lastKnown = readLastKnownCatalogEntry(lastKnownPath, fallbackKey);
          if (lastKnown) {
            console.debug(
              `[sdk] list-models(${backendKey}) unavailable, serving last-known-good catalog from ${lastKnown.fetchedAt}`,
            );
            const result = {
              ok: true,
              currentModelId: remapLastKnownCurrentModelId(lastKnown),
              models: lastKnown.models,
              warning: `${configuredPathError?.message || String(configuredPathError)} — serving the last-known-good catalog fetched at ${lastKnown.fetchedAt}`,
              source: "last-known-good",
              fetchedAt: lastKnown.fetchedAt,
            };
            if (!isFreshModelCatalog(lastKnown)) {
              setSdkModelCacheEntry(sdkModelRefreshFailures, fallbackKey, { at: Date.now(), result }, {
                ttlMs: MODEL_CATALOG_RETRY_MS,
              });
            }
            recordResolvedKeyAlias(fallbackKey);
            return result;
          }
          throw configuredPathError;
        }
        const immediate = tryServeCachedCatalog(cacheKey);
        if (immediate) {
          const result = immediate.promise ? await immediate.promise : immediate.value;
          recordResolvedKeyAlias(cacheKey);
          return result;
        }

        if (isCursorCliLoginSentinel) {
          const stillSentinel = !cursorCliBinPath
            || cursorCliBinPath === "cursor"
            || /(?:^|[/\\])cursor$/i.test(cursorCliBinPath);
          if (stillSentinel && !force) {
            const aliasedKey = resolveAliasedKey();
            if (aliasedKey && aliasedKey !== cacheKey) {
              const aliasedImmediate = tryServeCachedCatalog(aliasedKey);
              if (aliasedImmediate) {
                const result = aliasedImmediate.promise ? await aliasedImmediate.promise : aliasedImmediate.value;
                cacheCursorBinFromKey(aliasedKey);
                recordResolvedKeyAlias(aliasedKey);
                return result;
              }
            }
          }
          // Any non-cached load (missing catalog, stale >=12h revalidation, or
          // forced refresh) re-probes the sentinel so a moved cursor-agent
          // binary is discovered automatically instead of staying pinned.
          let resolvedCursorBin = null;
          if (typeof probeCursorCliAuth === "function") {
            try {
              const cliAuth = await probeCursorCliAuth({ env: shellEnv });
              if (cliAuth?.binPath) resolvedCursorBin = cliAuth.binPath;
            } catch { /* best effort */ }
          }
          if (!resolvedCursorBin && (!cursorCliBinPath || stillSentinel)) {
            // Only `cursor-agent` — bare `agent` collides with other CLIs (e.g. Grok).
            resolvedCursorBin = await resolveCliFromPathAsync?.("cursor-agent", shellEnv)
              || null;
          }
          if (resolvedCursorBin) {
            cursorCliBinPath = resolvedCursorBin;
            setSdkModelCacheEntry(cursorCliBinCache, cursorBinCacheKey, {
              at: Date.now(),
              binPath: resolvedCursorBin,
            }, { ttlMs: MODEL_CATALOG_MAX_AGE_MS });
          } else {
            cursorCliBinCache.delete(cursorBinCacheKey);
          }
          const resolvedCacheKey = buildCacheKey();
          if (resolvedCacheKey !== cacheKey) {
            cacheKey = resolvedCacheKey;
            const resolvedImmediate = tryServeCachedCatalog(cacheKey);
            if (resolvedImmediate) {
              const result = resolvedImmediate.promise ? await resolvedImmediate.promise : resolvedImmediate.value;
              recordResolvedKeyAlias(cacheKey);
              return result;
            }
          } else if (!resolvedCursorBin) {
            const fallbackAliasedKey = resolveAliasedKey();
            if (fallbackAliasedKey && fallbackAliasedKey !== cacheKey) {
              cacheKey = fallbackAliasedKey;
              const fallbackImmediate = tryServeCachedCatalog(cacheKey);
              if (fallbackImmediate) {
                const result = fallbackImmediate.promise ? await fallbackImmediate.promise : fallbackImmediate.value;
                recordResolvedKeyAlias(cacheKey);
                return result;
              }
            }
          }
        }
        const loadPromise = (async () => {
          const abortController = new AbortController();
          try {
            // Include OpenCode cold startup in this single cancellable
            // catalog budget, then allow the normal provider-query budget.
            // Per-backend overrides (see MODEL_LIST_TIMEOUT_OVERRIDES_MS)
            // win over both the shared default and OpenCode's budget.
            const catalogBudgetMs = MODEL_LIST_TIMEOUT_OVERRIDES_MS[backendKey]
              ?? (backendKey === "opencode"
                ? getOpenCodeServerStartTimeoutMs() + MODEL_LIST_TIMEOUT_MS
                : MODEL_LIST_TIMEOUT_MS);
            const raw = await withTimeout(
              fetchSdkModelCatalog({
                backendKey,
                codexRuntime,
                driver,
                binPath,
                env,
                abortController,
                catalogDeadlineTs: Date.now() + catalogBudgetMs - MODEL_LIST_DEADLINE_HEADROOM_MS,
                cursorAuthMode: backendKey === "cursor" ? cursorAuthMode : undefined,
                cursorCliBinPath: backendKey === "cursor" ? cursorCliBinPath : undefined,
                codexAppServerRuntime: backendKey === "codex" ? getCodexAppServerRuntime() : null,
              }),
              catalogBudgetMs,
              abortController,
            );
            const { currentModelId, models } = normalizeSdkListModelsResult(raw);
            if (models.length === 0 && currentModelId && !force) {
              const existingLastKnown = readLastKnownCatalogEntry(lastKnownPath, cacheKey);
              if (existingLastKnown) {
                // Automatic stale-catalog revalidation returned only a current
                // model id without catalog rows: treat it as incomplete so the
                // picker keeps its saved choices and original catalog age while
                // honoring the reported current id.
                refreshLastKnownCatalogCurrentId(lastKnownPath, cacheKey, currentModelId);
                const preserved = readLastKnownCatalogEntry(lastKnownPath, cacheKey) || existingLastKnown;
                const hasCurrentRow = preserved.models.some((model) => model && (
                  model.id === currentModelId
                  || (Array.isArray(model.thinkingLevels)
                    && model.thinkingLevels.some((level) => `${model.id}/${level}` === currentModelId))
                ));
                const preservedModels = hasCurrentRow
                  ? preserved.models
                  : [...preserved.models, { id: currentModelId, name: currentModelId }];
                const result = {
                  ok: true,
                  currentModelId: remapLastKnownCurrentModelId({
                    ...preserved,
                    models: preservedModels,
                    currentModelId,
                  }),
                  models: preservedModels,
                  source: "last-known-good",
                  fetchedAt: preserved.fetchedAt,
                };
                if (!isFreshModelCatalog(preserved)) {
                  setSdkModelCacheEntry(sdkModelRefreshFailures, cacheKey, { at: Date.now(), result }, {
                    ttlMs: MODEL_CATALOG_RETRY_MS,
                  });
                }
                recordResolvedKeyAlias(cacheKey);
                return result;
              }
            }
            sdkModelRefreshFailures.delete(cacheKey);
            const fetchedAt = new Date().toISOString();
            // Do not cache degraded empty catalogs: listOpenCodeModels and
            // other drivers often return [] on timeout/startup failure, and
            // pinning that for TTL would block recovery (matches renderer
            // sdkRuntimeModelCache behavior).
            if (shouldCacheModels && (models.length > 0 || currentModelId)) {
              setSdkModelCacheEntry(sdkModelCache, cacheKey, { at: Date.now(), currentModelId, models, fetchedAt });
            }
            // Persist the good catalog so a later live failure (CLI update,
            // cold-boot race, dead binary) can serve it instead of presets.
            // Best-effort: an IO error must never fail the fetch itself.
            if (models.length > 0) {
              writeLastKnownCatalogEntry(lastKnownPath, cacheKey, {
                backend: backendKey,
                models,
                currentModelId,
              });
              recordResolvedKeyAlias(cacheKey);
            } else if (currentModelId) {
              // A current-only success still advertises a usable selection.
              // Keep previous rows when available; otherwise persist that
              // selection as one visible row for a later failed load.
              if (readLastKnownCatalogEntry(lastKnownPath, cacheKey)) {
                refreshLastKnownCatalogCurrentId(lastKnownPath, cacheKey, currentModelId);
              } else {
                writeLastKnownCatalogEntry(lastKnownPath, cacheKey, {
                  backend: backendKey,
                  models: [{ id: currentModelId, name: currentModelId }],
                  currentModelId,
                });
              }
              recordResolvedKeyAlias(cacheKey);
            }
            return {
              ok: true,
              currentModelId,
              models,
              source: "live",
              fetchedAt,
            };
          } catch (err) {
            // Live attempts happen only when there was nothing to show (no
            // cache, no persisted entry) or on an explicit force refresh, so
            // this catch is the failure path for exactly those cases: serve
            // the last-known-good catalog persisted from a prior success
            // (preferred over presets, including copilot's single `auto`
            // entry) with a warning — the user acted, or the auto first fetch
            // failed and the renderer keeps its curated presets. The warning
            // keeps the renderer's retry banner, and the marker lets the UI
            // say the list is the previous success.
            const lastKnown = readLastKnownCatalogEntry(lastKnownPath, cacheKey);
            if (lastKnown) {
              console.debug(
                `[sdk] list-models(${backendKey}) unavailable, serving last-known-good catalog from ${lastKnown.fetchedAt}`,
              );
              const result = {
                ok: true,
                currentModelId: remapLastKnownCurrentModelId(lastKnown),
                models: lastKnown.models,
                warning: `${err?.message || String(err)} — serving the last-known-good catalog fetched at ${lastKnown.fetchedAt}`,
                source: "last-known-good",
                fetchedAt: lastKnown.fetchedAt,
              };
              if (!isFreshModelCatalog(lastKnown)) {
                setSdkModelCacheEntry(sdkModelRefreshFailures, cacheKey, { at: Date.now(), result }, {
                  ttlMs: MODEL_CATALOG_RETRY_MS,
                });
              }
              recordResolvedKeyAlias(cacheKey);
              return result;
            }
            console.debug(`[sdk] list-models(${backendKey}) unavailable, using curated presets`);
            return {
              ok: true,
              currentModelId: null,
              models: [],
              warning: err?.message || String(err),
            };
          }
        })();

        sdkModelInFlight.set(cacheKey, loadPromise);
        try {
          return await loadPromise;
        } finally {
          if (sdkModelInFlight.get(cacheKey) === loadPromise) {
            sdkModelInFlight.delete(cacheKey);
          }
        }
      } catch (err) {
        // Degrade to [] so the renderer keeps its curated presets (never empty).
        console.debug(`[sdk] list-models(${backendKey}) unavailable, using curated presets`);
        return {
          ok: true,
          currentModelId: null,
          models: [],
          warning: err?.message || String(err),
        };
      }
    });

    ipcMain.handle("netcatty:ai:sdk-agent:steer", async (event, payload) => {
      if (!validateSender(event)) return { status: "failed", message: "Unauthorized IPC sender" };
      const requestId = String(payload?.requestId || "");
      const chatSessionId = String(payload?.chatSessionId || "");
      const prompt = String(payload?.prompt || "");
      const clientUserMessageId = String(payload?.clientUserMessageId || "");
      if (!requestId || !chatSessionId || !clientUserMessageId) {
        return { status: "failed", message: "Invalid Codex steer request" };
      }
      if (sdkRequestSessions.get(requestId) !== chatSessionId) {
        return { status: "inactive" };
      }
      const runtime = sdkRequestRuntimes.get(requestId);
      if (!runtime) return { status: "busy" };

      // SDK 0.3.258 Session.send() resets the active message stream, so it
      // cannot safely implement mid-turn steering.
      if (runtime.backendKey === "codebuddy") {
        return { status: "unsupported" };
      }

      if (runtime?.backendKey !== "codex" || runtime.codexRuntime !== "app-server") {
        return { status: "unsupported" };
      }

      let privacyEnabled;
      try {
        privacyEnabled = privacyService.checkSession(chatSessionId);
        assertPrivateAttachments(payload?.images, privacyEnabled);
      } catch (error) {
        return { status: "failed", message: error.message };
      }
      const stagedAttachments = [];
      const steerPrompt = buildSdkTurnPrompt({
        prompt,
        replayHistory: false,
        attachments: payload?.images,
        toolIntegrationMode: runtime.toolIntegrationMode,
        onStagedAttachment: (attachment) => stagedAttachments.push(attachment),
      });
      mcpServerBridge.updateAttachmentMetadata?.(stagedAttachments, chatSessionId);
      let protectedSteerPrompt;
      try {
        protectedSteerPrompt = privacyEnabled ? privacyService.redact(chatSessionId, steerPrompt) : steerPrompt;
      } catch (error) {
        return { status: "failed", message: error.message };
      }
      const result = await getCodexAppServerRuntime().steerTurn(requestId, {
        chatSessionId,
        prompt: protectedSteerPrompt,
        attachments: stagedAttachments,
        clientUserMessageId,
      });
      return result.status === "inactive" && sdkActiveStreams.has(requestId)
        ? { status: "busy" }
        : result;
    });

    ipcMain.handle("netcatty:ai:sdk-agent:cancel", async (event, { requestId, chatSessionId }) => {
      if (!validateSender(event)) return { ok: false, error: "Unauthorized IPC sender" };
      const ownedChatSessionId = sdkRequestSessions.get(requestId);
      // Caller text cannot select the legacy route for a delegated request.
      if (ownedChatSessionId && chatSessionId && ownedChatSessionId !== chatSessionId) return { ok: false, error: "Agent request ownership mismatch" };
      const effectiveChatSessionId = ownedChatSessionId || chatSessionId;
      if (mcpServerBridge.isPluginAgentConversation?.(effectiveChatSessionId)) {
        const native = sdkRequestRuntimes.get(requestId);
        if (!native?.delegationTag || native.senderId !== event.sender.id
          || sdkRequestSessions.get(requestId) !== effectiveChatSessionId) return { ok: false, error: "Agent turn unavailable" };
        try { mcpServerBridge.assertPluginAgentCaller(effectiveChatSessionId, event.sender.id, native.delegationTag); }
        catch { return { ok: false, error: "Agent turn unavailable" }; }
        sdkActiveStreams.get(requestId)?.abort();
        return { ok: true };
      }
      mcpServerBridge.setChatSessionCancelled?.(effectiveChatSessionId, true);
      mcpServerBridge.cancelPtyExecsForSession(effectiveChatSessionId);
      mcpServerBridge.cancelWorkerBackgroundJobsForSession?.(effectiveChatSessionId);
      mcpServerBridge.clearPendingApprovals(effectiveChatSessionId);
      void mcpServerBridge.cancelSftpOpsForSession?.(effectiveChatSessionId);
      await _codexAppServerRuntime?.cancelTurn(requestId);
      const controller = sdkActiveStreams.get(requestId);
      if (controller) {
        controller.abort();
        return { ok: true };
      }
      return { ok: false, error: "Stream not found" };
    });

    ipcMain.handle("netcatty:ai:sdk-agent:cleanup", async (event, { chatSessionId }) => {
      if (!validateSender(event)) return { ok: false, error: "Unauthorized IPC sender" };
      // This legacy route has no per-request identity. Delegated lifecycle is
      // owned by main's exact-turn lease, never a delayed chat-wide UI cleanup.
      if (mcpServerBridge.isPluginAgentConversation?.(chatSessionId)) return { ok: false, error: "Delegated Agent cleanup is main-owned" };
      mcpServerBridge.setChatSessionCancelled?.(chatSessionId, true);
      mcpServerBridge.cancelPtyExecsForSession(chatSessionId);
      mcpServerBridge.cancelWorkerBackgroundJobsForSession?.(chatSessionId);
      // Abort any in-flight SDK turns for this chat and drop their
      // request-scoped entries immediately: if a turn never settles (renderer
      // crash / window closed mid-stream), the stream handler's finally never
      // runs and sdkActiveStreams/sdkRequestSessions/sdkRequestRuntimes would
      // leak forever. Steer then reports "inactive" for these requests, which
      // is correct for a chat being torn down.
      for (const [requestId, requestChatSessionId] of [...sdkRequestSessions]) {
        if (requestChatSessionId !== chatSessionId) continue;
        try { sdkActiveStreams.get(requestId)?.abort(); } catch { /* best effort */ }
        sdkActiveStreams.delete(requestId);
        sdkRequestSessions.delete(requestId);
        sdkRequestRuntimes.delete(requestId);
      }
      deleteSdkSessionKeysForChat(sdkSessionIds, chatSessionId);
      // This also runs when sync replaces runtime state for a retained chat.
      // Keep privacy mappings and native-history provenance until explicit chat
      // deletion clears the shared privacy service. Its tombstone then prevents
      // any stale native ID from being reused.
      getCodebuddySessionManagerIfLoaded()?.closeForChat(chatSessionId);
      await _codexAppServerRuntime?.cleanupChatSession(chatSessionId);
      await mcpServerBridge.cleanupScopedMetadata(chatSessionId);
      return { ok: true };
    });

    ipcMain.handle("netcatty:ai:codex-app-server:interaction-response", async (event, payload) => {
      if (!validateSender(event)) return { ok: false, error: "Unauthorized IPC sender" };
      try {
        const ok = _codexAppServerRuntime?.respondInteraction(payload?.interactionId, payload, event.sender) === true;
        return ok ? { ok: true } : { ok: false, error: "Interaction not found" };
      } catch (error) {
        return { ok: false, error: error.message };
      }
    });

    ipcMain.handle("netcatty:ai:codex-app-server:interaction-cancel-timeout", async (event, payload) => {
      if (!validateSender(event)) return { ok: false, error: "Unauthorized IPC sender" };
      const cancelled = _codexAppServerRuntime?.cancelInteractionTimeout(
        payload?.interactionId,
        event.sender,
      ) === true;
      return { ok: true, cancelled };
    });

    ipcMain.handle("netcatty:ai:codex-app-server:status", async (event, payload) => {
      if (!validateSenderOrSettings(event)) return { ok: false, available: false, error: "Unauthorized IPC sender" };
      try {
        const shellEnv = await getShellEnv();
        let env = buildSdkAgentEnv({
          shellEnv,
          requestedAgentEnv: normalizeAgentEnv(payload?.agentEnv),
          withCliDiscoveryEnv,
          normalizeClaudeCodeExecutableEnv: normalizeClaudeCodeExecutableEnvForSdk,
        });
        const binPath = resolveSdkBackendBinPath({
          backendKey: "codex",
          configuredCommand: payload?.agentCommand,
          shellEnv,
          env,
          resolveCliFromPath,
          normalizeCliPathForPlatform,
          resolveSdkBinPath,
          resolveClaudeCodeExecutableForSdk,
          resolveCodexExecutableForSdk,
          resolveCodebuddyExecutableForSdk,
        });
        env = addCodexExecutableEnvForSdk(env, binPath);
        const result = await probeCodexAppServer({ binPath, env });
        return { ok: true, ...result };
      } catch (error) {
        return { ok: true, available: false, error: error?.message || String(error) };
      }
    });

    // --- CodeBuddy SDK 0.3.258 IPC handlers ---

    ipcMain.handle("netcatty:ai:sdk-agent:mcp-status", async (event, payload) => {
      if (!validateSender(event)) return { ok: false, error: "Unauthorized IPC sender" };
      try {
        const shellEnv = await getShellEnv();
        const env = buildSdkAgentEnv({
          shellEnv,
          requestedAgentEnv: normalizeAgentEnv(payload?.agentEnv),
          withCliDiscoveryEnv,
          normalizeClaudeCodeExecutableEnv: normalizeClaudeCodeExecutableEnvForSdk,
        });
        const binPath = resolveSdkBackendBinPath({
          backendKey: "codebuddy",
          configuredCommand: payload?.agentCommand,
          shellEnv, env,
          resolveCliFromPath, normalizeCliPathForPlatform, resolveSdkBinPath,
          resolveClaudeCodeExecutableForSdk, resolveCodexExecutableForSdk, resolveCodebuddyExecutableForSdk,
        });
        const status = await getCodebuddyDriver().getCodebuddyMcpStatus({ pathToCodebuddyCode: binPath, env });
        return { ok: true, servers: status };
      } catch (err) {
        return { ok: false, error: err?.message || String(err) };
      }
    });

    ipcMain.handle("netcatty:ai:sdk-agent:account-info", async (event, payload) => {
      if (!validateSender(event)) return { ok: false, error: "Unauthorized IPC sender" };
      try {
        const shellEnv = await getShellEnv();
        const env = buildSdkAgentEnv({
          shellEnv,
          requestedAgentEnv: normalizeAgentEnv(payload?.agentEnv),
          withCliDiscoveryEnv,
          normalizeClaudeCodeExecutableEnv: normalizeClaudeCodeExecutableEnvForSdk,
        });
        const binPath = resolveSdkBackendBinPath({
          backendKey: "codebuddy",
          configuredCommand: payload?.agentCommand,
          shellEnv, env,
          resolveCliFromPath, normalizeCliPathForPlatform, resolveSdkBinPath,
          resolveClaudeCodeExecutableForSdk, resolveCodexExecutableForSdk, resolveCodebuddyExecutableForSdk,
        });
        const info = await getCodebuddyDriver().getCodebuddyAccountInfo({ pathToCodebuddyCode: binPath, env });
        return { ok: true, account: info };
      } catch (err) {
        return { ok: false, error: err?.message || String(err) };
      }
    });

    ipcMain.handle("netcatty:ai:sdk-agent:elicitation-response", async (event, payload) => {
      if (!validateSender(event)) return { ok: false, error: "Unauthorized IPC sender" };
      const { elicitationId, action, content } = payload || {};
      if (!elicitationId) return { ok: false, error: "Missing elicitationId" };
      const form = agentForms.get(elicitationId);
      if (form && form.sender.id !== event.sender?.id) {
        return { ok: false, error: "Elicitation does not belong to this renderer" };
      }
      if (form && action === "accept" && form.validateContent && !form.validateContent(content)) {
        return { ok: false, error: "Please check the answers and try again." };
      }
      const sessionManager = getCodebuddySessionManagerIfLoaded();
      const pending = form || sessionManager?.elicitationPending?.get(elicitationId);
      if (!pending) return { ok: false, error: "Elicitation not found or already resolved" };
      let protectedContent = content;
      if (content !== undefined && content !== null) {
        try {
          privacyService.checkSession(pending.chatSessionId);
          protectedContent = redactSdkAnswerContent(privacyService, pending.chatSessionId, content);
        } catch (error) {
          return { ok: false, error: error.message };
        }
      }
      const resolved = form ? agentForms.respond(elicitationId, event.sender, action, protectedContent)
        : sessionManager.resolveElicitation(elicitationId, {
        action: action || "cancel",
        content: protectedContent || undefined,
      });
      return resolved ? { ok: true } : { ok: false, error: "Elicitation not found or already resolved" };
    });

    ipcMain.handle("netcatty:ai:sdk-agent:plugin-install", async (event, payload) => {
      if (!validateSender(event)) return { ok: false, error: "Unauthorized IPC sender" };
      try {
        const result = await getCodebuddyDriver().codebuddyInstallPlugin(payload?.options || {});
        return { ok: true, result };
      } catch (err) {
        return { ok: false, error: err?.message || String(err) };
      }
    });

    ipcMain.handle("netcatty:ai:sdk-agent:plugin-enable", async (event, payload) => {
      if (!validateSender(event)) return { ok: false, error: "Unauthorized IPC sender" };
      try {
        const result = await getCodebuddyDriver().codebuddyEnablePlugin(payload?.name, payload?.marketplace);
        return { ok: true, result };
      } catch (err) {
        return { ok: false, error: err?.message || String(err) };
      }
    });

    ipcMain.handle("netcatty:ai:sdk-agent:plugin-disable", async (event, payload) => {
      if (!validateSender(event)) return { ok: false, error: "Unauthorized IPC sender" };
      try {
        const result = await getCodebuddyDriver().codebuddyDisablePlugin(payload?.name, payload?.marketplace);
        return { ok: true, result };
      } catch (err) {
        return { ok: false, error: err?.message || String(err) };
      }
    });

    ipcMain.handle("netcatty:ai:sdk-agent:marketplace-install", async (event, payload) => {
      if (!validateSender(event)) return { ok: false, error: "Unauthorized IPC sender" };
      try {
        const result = await getCodebuddyDriver().codebuddyInstallMarketplace(payload?.options || {});
        return { ok: true, result };
      } catch (err) {
        return { ok: false, error: err?.message || String(err) };
      }
    });

    ipcMain.handle("netcatty:ai:sdk-agent:marketplace-remove", async (event, payload) => {
      if (!validateSender(event)) return { ok: false, error: "Unauthorized IPC sender" };
      try {
        const result = await getCodebuddyDriver().codebuddyRemoveMarketplace(payload?.options || {});
        return { ok: true, result };
      } catch (err) {
        return { ok: false, error: err?.message || String(err) };
      }
    });

    // Expose teardown so aiBridge.cleanup() can abort active streams and close
    // persistent SDK runtimes, including idle CodeBuddy V2 sessions. The
    // request-scoped maps are also exposed for lifecycle tests.
    ctx.sdkActiveStreams = sdkActiveStreams;
    ctx.sdkRequestSessions = sdkRequestSessions;
    ctx.sdkRequestRuntimes = sdkRequestRuntimes;
    ctx.sdkModelCache = sdkModelCache; // exposed for catalog tests
    ctx.sdkModelRefreshFailures = sdkModelRefreshFailures; // exposed for catalog tests
    ctx.sdkModelKeyAliases = sdkModelKeyAliases; // exposed for catalog tests
    ctx.cursorCliBinCache = cursorCliBinCache; // exposed for catalog tests
    Object.defineProperty(ctx, "codexAppServerRuntime", {
      enumerable: true,
      configurable: true,
      get() {
        return getCodexAppServerRuntime();
      },
    });
    Object.defineProperty(ctx, "codebuddySessionManager", {
      enumerable: true,
      configurable: true,
      get() {
        return getCodebuddySessionManager();
      },
    });
    ctx.closeCodexAppServerRuntimeIfLoaded = () => _codexAppServerRuntime?.close?.();
    ctx.closeCodebuddySessionsIfLoaded = () => getCodebuddySessionManagerIfLoaded()?.closeAll?.();
  }
}

module.exports = {
  registerSdkStreamHandlers,
  MODEL_LIST_TIMEOUT_OVERRIDES_MS,
  resolveBackendKey,
  resolveSdkBackendBinPath,
  buildSdkSessionKey,
  buildSdkModelCacheKey,
  SDK_MODEL_CACHE_ENV_KEYS,
  getSdkModelCacheEntry,
  setSdkModelCacheEntry,
  normalizeSdkListModelsResult,
  resolveSdkPromptPlacement,
  resolveSdkResumeSessionId,
  expireSiblingCursorCliModeSessions,
  expireSiblingGrokRuntimeSessions,
  shouldCacheSdkRuntimeModels,
  fetchSdkModelCatalog,
  normalizeHistoryMessages,
  formatSdkHistoryReplaySection,
  buildSdkTurnPrompt,
  shouldReplaySdkHistory,
};
