import { localStorageAdapter } from '../../infrastructure/persistence/localStorageAdapter';
import {
  STORAGE_KEY_AI_ACTIVE_SESSION_MAP,
  STORAGE_KEY_AI_SESSIONS,
  STORAGE_KEY_AI_SESSION_MESSAGE_CAP,
  STORAGE_KEY_CLOUD_SYNC_AI_SESSIONS,
} from '../../infrastructure/config/storageKeys';
import {
  DEFAULT_AI_SESSION_MESSAGE_CAP,
  normalizeAiSessionMessageCap,
} from '../../domain/aiSessionMessageCap';
import { retainUserExcerpts } from '../../domain/aiTaskHistory';
import type {
  AIDraft,
  AIPanelView,
  AISession,
  AIPermissionMode,
  AIToolIntegrationMode,
} from '../../infrastructure/ai/types';
import { findSafeChatMessageCompactionSplitIndex } from '../../infrastructure/ai/contextCompaction';
import {
  bumpDraftMutationVersionState,
  bumpDraftUploadGenerationState,
  getDraftUploadGenerationState,
} from './aiDraftState';
import {
  pruneInactiveScopedSessions,
  pruneInactiveScopedState,
} from './aiScopeCleanup';
import { emitAIStateChanged } from './aiStateEvents';
import { peekAgentRuntimeCleanup } from '../../infrastructure/ai/harness/agentRuntimeHandle';
import { redactSecretsForModel, setReversibleModelPrivacy } from '../../infrastructure/ai/harness/modelSecretRedaction';
import { DebouncedBackupMirror, readLiveSessionsArray, type AiSessionsBackupBridge, type BackupMirrorInput } from './aiSessionsBackup';
import {
  getQuarantinedAiSessionIds,
  idbDeleteSessionIds,
  idbPutMeta,
  idbPutSessions,
  isIndexedDbAvailable,
  openAiSessionsIdb,
  publishAiSessionsIdbChange,
  resetAiSessionsIdbForTests,
} from './aiSessionIdbStorage';

/** Typed accessor for the Electron IPC bridge exposed on `window.netcatty`. */
export interface AIBridge extends AiSessionsBackupBridge {
  aiSdkAgentCleanup?: (chatSessionId: string) => Promise<{ ok: boolean }>;
  aiPrivacyClearSession?: (chatSessionId: string) => Promise<{ ok: boolean; error?: string }>;
  deleteChatToolOutputsTemp?: (chatSessionId: string) => Promise<{ deletedCount: number }>;
  deleteTerminalToolOutputsEverywhereTemp?: (terminalSessionId: string) => Promise<{ deletedCount: number }>;
  aiMcpSetPermissionMode?: (mode: AIPermissionMode) => Promise<unknown> | unknown;
  aiMcpSetToolIntegrationMode?: (mode: AIToolIntegrationMode) => Promise<unknown> | unknown;
  aiMcpSetCommandBlocklist?: (blocklist: string[]) => Promise<unknown> | unknown;
  aiMcpSetCommandTimeout?: (timeout: number) => Promise<unknown> | unknown;
  aiMcpSetMaxIterations?: (maxIterations: number) => Promise<unknown> | unknown;
  /** Durability mirror: write one timestamped backup generation to disk. */
}

export function getAIBridge() {
  return (window as unknown as { netcatty?: AIBridge }).netcatty;
}


export const AI_STATE_CHANGED_DRAFTS_BY_SCOPE = 'netcatty:ai-drafts-by-scope';
export const AI_STATE_CHANGED_PANEL_VIEW_BY_SCOPE = 'netcatty:ai-panel-view-by-scope';

export type DraftsByScope = Partial<Record<string, AIDraft>>;
export type PanelViewByScope = Partial<Record<string, AIPanelView>>;

export async function cleanupSdkAgentSessions(sessionIds: string[]): Promise<void> {
  const bridge = getAIBridge();
  if (sessionIds.length === 0) return;
  await Promise.all(sessionIds.map((sessionId) => bridge?.aiSdkAgentCleanup?.(sessionId).catch(() => {})));
}

/**
 * Reset both renderer-side Catty transcript context (SessionStateStore,
 * compaction cache, traces, tool outputs) and main-process native SDK threads
 * when a chat's transcript is replaced or rolled back via backup/sync.
 */
export async function resetReplacedAIChatSessions(sessionIds: string[]): Promise<void> {
  if (sessionIds.length === 0) return;
  const runtime = peekAgentRuntimeCleanup();
  for (const sessionId of sessionIds) {
    runtime?.clearChatTranscriptContext?.(sessionId);
  }
  await cleanupSdkAgentSessions(sessionIds);
}

/**
 * Session ids explicitly deleted by the user (or by an authoritative cloud
 * merge). Their disappearance from the persisted set must not trigger the
 * pre-eviction backup generation — only cap-driven drops should.
 */
const intentionallyDeletedSessionIds = new Set<string>();

export function cleanupDeletedAIChatSessions(sessionIds: string[]) {
  const bridge = getAIBridge();
  if (sessionIds.length === 0) return;
  // Only the startup-light handle is imported here; the runtime registers it
  // when created. Without a runtime there is no in-memory runtime state, but
  // the reversible-privacy flag (set outside the runtime) and the
  // main-process privacy mapping may still exist, so always clear those.
  const runtime = peekAgentRuntimeCleanup();
  for (const sessionId of sessionIds) {
    intentionallyDeletedSessionIds.add(sessionId);
    if (runtime) {
      runtime.clearChatSession(sessionId);
    } else {
      setReversibleModelPrivacy(sessionId, false);
      void bridge?.aiPrivacyClearSession?.(sessionId).catch(() => {});
    }
    void bridge?.aiSdkAgentCleanup?.(sessionId).catch(() => {});
    void bridge?.deleteChatToolOutputsTemp?.(sessionId).catch(() => {});
  }
}

export function cleanupClosedTerminalSessions(terminalSessionIds: string[]) {
  const bridge = getAIBridge();
  const runtime = peekAgentRuntimeCleanup();
  for (const terminalSessionId of new Set(terminalSessionIds)) {
    runtime?.clearTerminalSession(terminalSessionId);
    void bridge?.deleteTerminalToolOutputsEverywhereTemp?.(terminalSessionId).catch(() => {});
  }
}

function isScopeKeyActive(scopeKey: string, activeTargetIds: Set<string>) {
  const separatorIndex = scopeKey.indexOf(':');
  if (separatorIndex === -1) return true;

  const scopeType = scopeKey.slice(0, separatorIndex);
  if (scopeType === 'global') return true;

  const targetId = scopeKey.slice(separatorIndex + 1);
  if (!targetId) return true;

  return activeTargetIds.has(targetId);
}

/** Last live terminal/workspace target ids observed by orphan cleanup. */
export let latestAIActiveTargetIdsSnapshot: Set<string> = new Set();

export function cleanupOrphanedAISessions(activeTargetIds: Set<string>) {
  latestAIActiveTargetIdsSnapshot = activeTargetIds;
  // Child maintenance effects run before the provider's boot effects. Keep
  // the live targets for post-hydration cleanup without adopting stale legacy
  // history as authoritative state while IndexedDB is still loading.
  if (!isAiSessionsHydrationComplete()) return;
  const currentSessions = latestAISessionsSnapshot ?? getPersistedAiSessionsSnapshot();

  // Sessions shown by a still-live scope must be protected from cleanup
  // even when their own `scope.targetId` points at a closed terminal —
  // history can be resumed into a different terminal and we must not
  // delete it outright while it's actively being used.
  const preCleanupActiveSessionMap = latestAIActiveSessionMapSnapshot
    ?? localStorageAdapter.read<Record<string, string | null>>(STORAGE_KEY_AI_ACTIVE_SESSION_MAP)
    ?? {};
  const activeSessionIds = new Set<string>();
  for (const [scopeKey, sessionId] of Object.entries(preCleanupActiveSessionMap)) {
    if (!sessionId) continue;
    if (!isScopeKeyActive(scopeKey, activeTargetIds)) continue;
    activeSessionIds.add(sessionId);
  }

  const nextSessionCleanup = pruneInactiveScopedSessions(
    currentSessions,
    activeTargetIds,
    activeSessionIds,
  );

  if (nextSessionCleanup.orphanedSessionIds.length > 0) {
    cleanupSdkAgentSessions(nextSessionCleanup.orphanedSessionIds);
  }

  // Issue #4015 R2: a dropped chat is recoverable now, so mark it dangling
  // instead of stripping its record or pointer. `/chats` lists dangling chats
  // with a rebind affordance; the flag clears when the chat is rebound or its
  // scope target becomes live again.
  const orphanedIds = new Set(nextSessionCleanup.orphanedSessionIds);
  let sessionsMarked = false;
  const markedSessions = currentSessions.map((session) => {
    if (orphanedIds.has(session.id)) {
      if (session.scopeDangling) return session;
      sessionsMarked = true;
      return { ...session, scopeDangling: true };
    }
    if (
      session.scopeDangling
      && (!session.scope.targetId || activeTargetIds.has(session.scope.targetId))
    ) {
      sessionsMarked = true;
      const { scopeDangling: _cleared, ...rest } = session;
      return rest as AISession;
    }
    return session;
  });

  if (sessionsMarked) {
    setLatestAISessionsSnapshot(markedSessions);
    writeSessionsForStorage(markedSessions);
    emitAIStateChanged(STORAGE_KEY_AI_SESSIONS);
  }

  // Issue #4015 R2: keep active-pointer entries for scopes whose target
  // closed. Clearing them used to make dangling chats invisible (rank 0) and
  // unrecoverable from the UI; the pointer is rewritten on rebind instead.
  const currentDraftsByScope = latestAIDraftsByScopeSnapshot ?? {};
  const currentPanelViewByScope = latestAIPanelViewByScopeSnapshot ?? {};
  const prunedScopedState = pruneInactiveScopedState(
    currentDraftsByScope,
    currentPanelViewByScope,
    activeTargetIds,
  );

  if (prunedScopedState.draftsByScope !== currentDraftsByScope) {
    for (const scopeKey of Object.keys(currentDraftsByScope)) {
      if (scopeKey in prunedScopedState.draftsByScope) continue;
      bumpDraftMutationVersion(scopeKey);
      bumpDraftUploadGeneration(scopeKey);
    }
    setLatestAIDraftsByScopeSnapshot(prunedScopedState.draftsByScope);
    emitAIStateChanged(AI_STATE_CHANGED_DRAFTS_BY_SCOPE);
  }

  if (prunedScopedState.panelViewByScope !== currentPanelViewByScope) {
    for (const scopeKey of Object.keys(currentPanelViewByScope)) {
      if (scopeKey in prunedScopedState.panelViewByScope) continue;
      bumpDraftMutationVersion(scopeKey);
    }
    setLatestAIPanelViewByScopeSnapshot(prunedScopedState.panelViewByScope);
    emitAIStateChanged(AI_STATE_CHANGED_PANEL_VIEW_BY_SCOPE);
  }
}


/**
 * Maximum number of sessions kept in the persisted store. IndexedDB has no
 * shared byte quota, so retention is a plain count cap; the cap only exists
 * to keep history from growing without bound.
 */
const MAX_STORED_SESSIONS = 1000;

/**
 * Per-session message cap, read from user settings (clamped to 50–2000,
 * default 200). Read on every write so a lowered cap trims the oldest
 * messages on the next write; a raised cap stops further trimming.
 * Best-effort: an unavailable storage layer keeps the default cap.
 */
export function readAiSessionMessageCap(): number {
  try {
    return normalizeAiSessionMessageCap(
      localStorageAdapter.readNumber(STORAGE_KEY_AI_SESSION_MESSAGE_CAP)
        ?? DEFAULT_AI_SESSION_MESSAGE_CAP,
    );
  } catch {
    return DEFAULT_AI_SESSION_MESSAGE_CAP;
  }
}

/** The message count limit can be reached before Catty's token budget. */
export function trimAiSessionHistory(
  session: AISession,
  messageCap: number,
  { pinSystemMessages = false } = {},
): AISession {
  if (session.messages.length <= messageCap) return session;
  const history = pinSystemMessages
    ? session.messages.filter(message => message.role !== 'system')
    : session.messages;
  const pinned = session.messages.length - history.length;
  // Keep a tool call with its results, even if that slightly exceeds the cap.
  const keep = pinSystemMessages ? Math.max(1, messageCap - pinned) : messageCap;
  const dropped = findSafeChatMessageCompactionSplitIndex(history, keep);
  if (!dropped) return session;

  const previous = session.contextCompaction;
  const covered = Math.max(0, previous?.compactedMessageCount ?? 0);
  let retainedCount = covered;
  let remaining = dropped;
  const additions: string[] = [];
  const messages = session.messages.filter((message, index) => {
    if (!remaining || (pinSystemMessages && message.role === 'system')) return true;
    remaining--;
    if (index < covered) {
      retainedCount--;
    } else if (session.agentId === 'catty' && message.role === 'user' && !message.cattyInputRejected
      && typeof message.content === 'string' && message.content.trim()) {
      // Persist only masked text. A live session's reversible masking does
      // not apply to an excerpt that might be restored in a different session.
      additions.push(redactSecretsForModel(message.content));
    }
    return false;
  });
  const trimmed = { ...session, messages };
  if (previous || additions.length) {
    trimmed.contextCompaction = {
      ...previous,
      // Count-based retention alone must not display a model summary marker.
      summary: previous?.summary ?? '',
      compactedMessageCount: retainedCount,
      ...(additions.length ? { userExcerpts: retainUserExcerpts(previous?.userExcerpts, additions) } : {}),
    };
  }
  return trimmed;
}

/**
 * Prune sessions before writing to the persisted store to bound retention.
 * Only affects what is persisted — the in-memory state retains all messages
 * until the session is reloaded.
 *
 * - Keeps only the MAX_STORED_SESSIONS most-recently-updated sessions.
 * - Trims each session's messages to the last `messageCap` messages.
 */
export function pruneSessionsForStorage(
  sessions: AISession[],
  messageCap: number = readAiSessionMessageCap(),
): AISession[] {
  // Sort by updatedAt descending so we keep the newest
  const sorted = [...sessions].sort((a, b) => b.updatedAt - a.updatedAt);
  const limited = sorted.slice(0, MAX_STORED_SESSIONS);
  return limited.map(session => trimAiSessionHistory(session, messageCap));
}

export function prepareRestoredSessions(sessions: AISession[], syncEnabled: boolean): AISession[] {
  return syncEnabled ? sessions : pruneSessionsForStorage(sessions);
}

// ── IndexedDB persistence (issue #4123) ──
//
// Sessions are persisted one record per session. There is no global byte
// budget and no re-serialization ladder: the 2 MB localStorage budget existed
// to defend a shared quota against the cost of serializing the whole store on
// every write, and both are gone with per-record writes. Only a count cap
// (MAX_STORED_SESSIONS) and the per-session message cap remain.

/** Last set of sessions known to be persisted, for per-record diffing. */
let lastPersistedSessionsById: Map<string, AISession> = new Map();
/** Serialized write queue: IDB operations never interleave. */
let idbWriteQueue: Promise<void> = Promise.resolve();

/** Test hook: reset diff state between tests. */
export function __resetIdbPersistenceForTests() {
  lastPersistedSessionsById = new Map();
  lastMirroredSessions = null;
  idbWriteQueue = Promise.resolve();
  // Tests swap the fake indexedDB factory between cases; the cached open
  // handle must not survive the swap.
  resetAiSessionsIdbForTests();
  // Tests simulate the post-boot state by default; the boot-gating cases
  // call __resetAiSessionsHydrationForTests() to go back to pending.
  markAiSessionsHydrationComplete();
}

/** Test hook: resolve once every queued IndexedDB sync has settled. */
export function __flushIdbWritesForTests(): Promise<void> {
  return idbWriteQueue.then(() => undefined, () => undefined);
}

// ── Boot hydration signal (issue #4125 review) ──
//
// Settles once useAIState's boot load has finished (IndexedDB read, legacy
// migration, disk-backup restore). Sync collection and the active-pointer
// validation must not run before it: a pre-hydration collect reads the
// stale legacy localStorage store and would overwrite newer IndexedDB
// records, and pointer validation against the initially-empty in-memory
// array would null every pointer before the real sessions arrive.

let aiSessionsHydrationComplete = false;

export function isAiSessionsHydrationComplete(): boolean {
  return aiSessionsHydrationComplete;
}

/** Called by useAIState's boot effect when the boot load settles. */
export function markAiSessionsHydrationComplete(): void {
  aiSessionsHydrationComplete = true;
}

/** Test hook: return the hydration signal to the pre-boot (pending) state. */
export function __resetAiSessionsHydrationForTests(): void {
  aiSessionsHydrationComplete = false;
}

/** Seed the diff baseline after a boot load or migration. */
export function seedLastPersistedSessions(sessions: AISession[]) {
  lastPersistedSessionsById = new Map(sessions.map(session => [session.id, session]));
}

/**
 * Read the persisted session set synchronously. Source of truth is the
 * in-memory snapshot held by useAIState; this accessor returns the last set
 * handed to `writeSessionsForStorage`, falling back to the read-only legacy
 * localStorage store (kept untouched for one release).
 */
export function getPersistedAiSessionsSnapshot(): AISession[] {
  if (lastPersistedSessionsById.size > 0) {
    return Array.from(lastPersistedSessionsById.values())
      .sort((a, b) => (b.updatedAt ?? 0) - (a.updatedAt ?? 0));
  }
  return readLiveSessionsArray(localStorageAdapter.readString(STORAGE_KEY_AI_SESSIONS));
}

function queueIdbSessionSync(
  changed: AISession[],
  removedIds: string[],
  prevById: Map<string, AISession>,
  persisted: AISession[],
  fromSync: boolean,
) {
  if (changed.length === 0 && removedIds.length === 0) return;
  idbWriteQueue = idbWriteQueue
    .then(async () => {
      if (!isIndexedDbAvailable()) return;
      const db = await openAiSessionsIdb();
      // Per-record write: only the changed sessions are put, only removed
      // ids are deleted.
      if (changed.length > 0) await idbPutSessions(db, changed);
      if (removedIds.length > 0) await idbDeleteSessionIds(db, removedIds);
      await idbPutMeta(db, 'schemaVersion', 1);
      await idbPutMeta(db, 'lastWriteAt', Date.now());
      publishAiSessionsIdbChange(!fromSync);
    })
    .catch((error) => {
      // IndexedDB failures must never break the in-memory session state.
      // Reset the diff baseline so the next write retries every record, and
      // fall back to the legacy localStorage key so a corrupt/unavailable
      // IndexedDB still leaves a restorable trace (via the disk mirror).
      console.warn('[AIState] IndexedDB session sync failed:', error);
      lastPersistedSessionsById = new Map(prevById);
      try {
        localStorageAdapter.writeString(STORAGE_KEY_AI_SESSIONS, JSON.stringify(persisted));
      } catch {
        // Legacy fallback is best-effort too.
      }
    });
}

// Durability mirror (issue #4015 follow-up): every write also schedules a
// debounced disk backup so a wiped/recreated profile does not take the chat
// history with it. The persisted JSON is mirrored; when the count cap evicts
// sessions, a PRE-eviction generation is written first so evicted chats stay
// recoverable from disk (the blind spot found in issue #4123).
const backupMirror = new DebouncedBackupMirror((json) => {
  try {
    void getAIBridge()?.aiSessionsBackupWrite?.({ json })?.catch(() => {});
  } catch {
    // Backup failures must never break chat persistence.
  }
});

let aiSessionsBackupRecoveryPending = false;

/** Partial migration must not rotate away generations holding disk-only chats. */
export function setAiSessionsBackupRecoveryPending(pending: boolean) {
  aiSessionsBackupRecoveryPending = pending;
  if (pending) backupMirror.reset();
}

export function flushBackupMirror() {
  try {
    backupMirror.flushNow();
  } catch {
    // Unload and persistence must remain fail-safe.
  }
}

export function __resetBackupMirrorForTests() {
  backupMirror.reset();
  aiSessionsBackupRecoveryPending = false;
  lastMirroredSessions = null;
}

export function scheduleBackupMirror(input: BackupMirrorInput) {
  if (aiSessionsBackupRecoveryPending) return;
  try {
    backupMirror.schedule(input);
  } catch {
    // ignore
  }
}

/** Write one immediate backup generation (bypasses the debounce window). */
function writeImmediateBackupGeneration(json: string) {
  if (aiSessionsBackupRecoveryPending) return;
  try {
    backupMirror.schedule(json);
    backupMirror.flushNow();
  } catch {
    // Backup failures must never break chat persistence.
  }
}

/**
 * Perf (#4121): the exact same immutable sessions array is often written
 * again by the debounced save path and by cloud-sync collection; skipping
 * the re-stringify for a reference-identical set keeps that cheap. The
 * per-record IDB diff below already makes the store write itself cheap.
 */
let lastMirroredSessions: AISession[] | null = null;

/**
 * Persist sessions. Writes go to IndexedDB, one record per session, through a
 * serialized queue; errors are logged, never thrown. Returns true when the
 * persisted set was computed (in-memory state remains authoritative either
 * way).
 */
export function writeSessionsForStorage(
  sessions: AISession[],
  options?: { deletedSessionIds?: readonly string[]; fromSync?: boolean },
): boolean {
  try {
    // Explicitly deleted ids never count as cap eviction (they also must not
    // trigger a pre-eviction backup generation).
    for (const id of options?.deletedSessionIds ?? []) intentionallyDeletedSessionIds.add(id);
    // Synced records are authoritative after restart: never prune them, or
    // local retention would turn into cloud deletion on the next sync.
    const syncEnabled = !!localStorageAdapter.read<{ enabled?: boolean }>(
      STORAGE_KEY_CLOUD_SYNC_AI_SESSIONS,
    )?.enabled;
    const persisted = syncEnabled ? sessions : pruneSessionsForStorage(sessions);

    const prevById = lastPersistedSessionsById;
    const persistedIds = new Set(persisted.map(session => session.id));

    // Count-cap eviction: sessions that drop out of the persisted set without
    // being explicitly deleted get a pre-eviction disk generation containing
    // the full pre-eviction store, so they remain recoverable.
    const evicted = Array.from(prevById.entries())
      .filter(([id]) => !persistedIds.has(id) && !intentionallyDeletedSessionIds.has(id))
      .map(([, session]) => session);
    intentionallyDeletedSessionIds.clear();
    if (evicted.length > 0) {
      writeImmediateBackupGeneration(JSON.stringify(sessions));
      console.warn(
        `[AIState] Retention cap evicted ${evicted.length} session(s); a pre-eviction backup generation was written to disk.`,
      );
    }

    // Per-record diff (synchronous: the baseline must advance even when
    // IndexedDB is unavailable, and callers read the snapshot right after).
    // Never delete or overwrite quarantined records during normal saves; they
    // stay intact until the user explicitly removes them from Settings.
    const quarantinedIds = new Set(getQuarantinedAiSessionIds());
    const changed = persisted.filter(
      session => !quarantinedIds.has(session.id) && prevById.get(session.id) !== session,
    );
    const removedIds = Array.from(prevById.keys()).filter(
      id => !persistedIds.has(id) && !quarantinedIds.has(id),
    );
    lastPersistedSessionsById = new Map(persisted.map(session => [session.id, session]));

    if (changed.length > 0 || removedIds.length > 0 || lastMirroredSessions === null) {
      if (!aiSessionsBackupRecoveryPending) {
        scheduleBackupMirror(() => JSON.stringify(persisted));
        lastMirroredSessions = persisted;
      }
    }
    queueIdbSessionSync(changed, removedIds, prevById, persisted, options?.fromSync === true);
    return true;
  } catch (error) {
    console.warn('[AIState] Failed to persist AI sessions:', error);
    return false;
  }
}

export let latestAISessionsSnapshot: AISession[] | null = null;
export let latestAIActiveSessionMapSnapshot: Record<string, string | null> | null = null;
export let latestAIDraftsByScopeSnapshot: DraftsByScope | null = null;
export let latestAIPanelViewByScopeSnapshot: PanelViewByScope | null = null;
let latestAIDraftMutationVersionByScopeSnapshot: Record<string, number> = {};
let latestAIDraftUploadGenerationByScopeSnapshot: Record<string, number> = {};


/**
 * Issue #4015 R2: rewrite the active-session map when rebinding a dangling
 * chat. Drops every pointer that still names `sessionId` under a different
 * scope key, then sets the new scope as active. Callers must persist and
 * publish the returned map (do not rebuild from a stale snapshot).
 */
export function rebindActiveSessionMap(
  activeSessionIdMap: Record<string, string | null>,
  sessionId: string,
  scopeKey: string,
): Record<string, string | null> {
  let next = activeSessionIdMap;
  for (const [key, id] of Object.entries(activeSessionIdMap)) {
    if (id !== sessionId || key === scopeKey) continue;
    if (next === activeSessionIdMap) next = { ...activeSessionIdMap };
    delete next[key];
  }
  if (next[scopeKey] === sessionId) return next;
  return { ...next, [scopeKey]: sessionId };
}

export function setLatestAISessionsSnapshot(sessions: AISession[]) {
  latestAISessionsSnapshot = sessions;
}

export function setLatestAIActiveSessionMapSnapshot(activeSessionIdMap: Record<string, string | null>) {
  latestAIActiveSessionMapSnapshot = activeSessionIdMap;
}

export function prewarmAIStateStorageSnapshots() {
  try {
    // Sessions are no longer prewarmed from localStorage: the primary store is
    // IndexedDB and loads asynchronously in useAIState. Prewarming the stale
    // read-only legacy key would make the boot loader skip the IndexedDB
    // contents ("never restore over non-empty live state").
    if (latestAIActiveSessionMapSnapshot === null) {
      latestAIActiveSessionMapSnapshot =
        localStorageAdapter.read<Record<string, string | null>>(STORAGE_KEY_AI_ACTIVE_SESSION_MAP) ?? {};
    }
  } catch (error) {
    console.warn('[AIState] Failed to prewarm AI state storage snapshots:', error);
  }
}

export function setLatestAIDraftsByScopeSnapshot(draftsByScope: DraftsByScope) {
  latestAIDraftsByScopeSnapshot = draftsByScope;
}

export function setLatestAIPanelViewByScopeSnapshot(panelViewByScope: PanelViewByScope) {
  latestAIPanelViewByScopeSnapshot = panelViewByScope;
}

export function bumpDraftMutationVersion(scopeKey: string) {
  latestAIDraftMutationVersionByScopeSnapshot = bumpDraftMutationVersionState(
    latestAIDraftMutationVersionByScopeSnapshot,
    scopeKey,
  );
}

export function getDraftUploadGeneration(scopeKey: string) {
  return getDraftUploadGenerationState(
    latestAIDraftUploadGenerationByScopeSnapshot,
    scopeKey,
  );
}

export function bumpDraftUploadGeneration(scopeKey: string) {
  latestAIDraftUploadGenerationByScopeSnapshot = bumpDraftUploadGenerationState(
    latestAIDraftUploadGenerationByScopeSnapshot,
    scopeKey,
  );
}
