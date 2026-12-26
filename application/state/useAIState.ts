import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { localStorageAdapter } from '../../infrastructure/persistence/localStorageAdapter';
import { readTitleNamingPreference } from './titleNamingPreference';
import { getTitleRequestStatus } from './titleRegenerationFeedback';
import {
  STORAGE_KEY_AI_HOST_PERMISSIONS,
  STORAGE_KEY_AI_SESSIONS,
  STORAGE_KEY_AI_SESSIONS_OVERFLOW,
  STORAGE_KEY_AI_SESSIONS_DISK_OVERFLOW,
  STORAGE_KEY_AI_ACTIVE_SESSION_MAP,
  STORAGE_KEY_AI_AGENT_MODEL_MAP,
  STORAGE_KEY_AI_AGENT_PROVIDER_MAP,
  STORAGE_KEY_AI_AGENT_THINKING_MAP,
  STORAGE_KEY_AI_AGENT_MID_TURN_DELIVERY_MAP,
  STORAGE_KEY_CLOUD_SYNC_AI_SESSIONS,
  STORAGE_KEY_UI_LANGUAGE,
} from '../../infrastructure/config/storageKeys';
import type {
  AIDraft,
  AISessionContextCompaction,
  AISession,
  HostAIPermission,
  ChatMessage,
  AISessionScope,
  ProviderConfig,
} from '../../infrastructure/ai/types';
import {
  activateDraftView,
  clearScopeDraftState,
  clearSessionViewsForSession,
  demoteImplicitSourceViewsForSession,
  draftsByScopeEqualIgnoringAllComposerText,
  ensureDraftForScopeState,
  pruneStaleSessionPanelViews,
  setDraftView,
  setSessionView,
  updateDraftForScope,
} from './aiDraftState';
import { convertFilesToUploads, type ConvertFilesResult } from './useFileUpload';
import { removeProviderReferences } from './aiProviderCleanup';
import { publishAISessionsSnapshot } from './aiSessionsStore';
import { planSessionFork } from '../../domain/aiSessionFork';
import {
  normalizeAgentMidTurnDeliveryMap,
  type AIMidTurnDeliveryMode,
} from '../../domain/aiMidTurnDelivery';
import {
  clearSessionMessageQueue,
  retargetDissolvedWorkspaceQueuedMessages,
  retargetReboundSessionQueuedMessages,
  retargetWorkspaceMemberLossQueuedMessages,
} from './aiMessageQueueStore';
import { getAiSessionScopeOrigin } from '../../domain/syncMerge';
import {
  AI_STATE_CHANGED_DRAFTS_BY_SCOPE,
  AI_STATE_CHANGED_PANEL_VIEW_BY_SCOPE,
  bumpDraftMutationVersion,
  bumpDraftUploadGeneration,
  cleanupDeletedAIChatSessions,
  cleanupOrphanedAISessions,
  flushBackupMirror,
  getAIBridge,
  resetReplacedAIChatSessions,
  getDraftUploadGeneration,
  getPersistedAiSessionsSnapshot,
  isAiSessionsHydrationComplete,
  latestAIActiveSessionMapSnapshot,
  latestAIActiveTargetIdsSnapshot,
  latestAIDraftsByScopeSnapshot,
  latestAIPanelViewByScopeSnapshot,
  latestAISessionsSnapshot,
  markAiSessionsHydrationComplete,
  prepareRestoredSessions,
  readAiSessionMessageCap,
  rebindActiveSessionMap,
  scheduleBackupMirror,
  seedLastPersistedSessions,
  setAiSessionsBackupRecoveryPending,
  writeSessionsForStorage,
  setLatestAIActiveSessionMapSnapshot,
  setLatestAIDraftsByScopeSnapshot,
  setLatestAIPanelViewByScopeSnapshot,
  setLatestAISessionsSnapshot,
  type DraftsByScope,
  type PanelViewByScope,
} from './aiStateSnapshots';
import {
  AI_SESSIONS_IDB_VERSION,
  AI_SESSIONS_META_LAST_WRITE_KEY,
  AI_SESSIONS_META_SCHEMA_VERSION_KEY,
  idbGetAllSessions,
  idbPutMeta,
  idbPutSessions,
  loadOrMigrateAiSessions,
  mirrorActiveSessionMapToIdb,
  openAiSessionsIdb,
  publishAiSessionsIdbChange,
  readActiveSessionMapFromIdb,
  subscribeAiSessionsIdbChange,
} from './aiSessionIdbStorage';
import {
  isMissingOrCorruptSessionsStore,
  mergeImportedSessions,
  planAiSessionsImport,
  type AiSessionsImportMode,
  type AiSessionsImportResult,
  parseBackupSessions,
  readLiveSessionsArray,
} from './aiSessionsBackup';
import { AI_STATE_CHANGED_EVENT, emitAIStateChanged } from './aiStateEvents';
import { useSharedAISettingsState } from './useAISettingsState';
import {
  handoffDissolvedWorkspaceAIScope,
  retargetWorkspaceActiveChatAfterMemberLoss,
  seedWorkspaceAIActiveSessionFromMembers,
} from '../../domain/workspaceAiScopeHandoff';
import {
  buildUndoLastTurnBranch,
  type UndoLastTurnRestoredDraft,
} from '../../domain/aiUndoLastTurn';
import {
  applySessionTitleIfCurrent,
  type UserTitleApproval,
  buildFallbackTitle,
  canAutoTitleSession,
  resolveEffectiveTitleModelConfig,
} from '../../domain/aiSessionTitle';
import type { generateSessionLlmTitle as GenerateSessionLlmTitleFn } from '../../infrastructure/ai/sessionTitleGeneration';
import type { ObserveTitleModel } from '../../domain/titleDiagnostics';

export type RegenerateSessionTitleResult =
  | { status: 'updated'; title: string }
  | { status: 'unchanged'; title: string }
  | { status: 'changed'; title: string }
  | { status: 'cancelled' }
  | { status: 'busy' }
  | { status: 'no-model' }
  | { status: 'protected' }
  | { status: 'empty' }
  | { status: 'error'; error: string; statusCode?: number };

function readConfiguredUiLanguage(): string | undefined {
  try {
    const stored = localStorageAdapter.readString(STORAGE_KEY_UI_LANGUAGE);
    if (stored && stored.trim()) return stored.trim();
  } catch {
    // Ignore storage read errors.
  }
  if (typeof navigator !== 'undefined' && typeof navigator.language === 'string' && navigator.language.trim()) {
    return navigator.language.trim();
  }
  return undefined;
}

export interface UseAIStateOptions {
  /** Optional test injection for one-shot LLM title generation. */
  generateSessionTitle?: typeof GenerateSessionLlmTitleFn;
}

export function useAIState(options?: UseAIStateOptions) {
  const [hostPermissions, setHostPermissionsRaw] = useState<HostAIPermission[]>(() =>
    localStorageAdapter.read<HostAIPermission[]>(STORAGE_KEY_AI_HOST_PERMISSIONS) ?? []
  );

  // ── Sessions ──
  // Memory-only initial state: the primary store is IndexedDB and loads
  // asynchronously in the boot effect below (issue #4123). The legacy
  // localStorage key is read-only fallback and must not pre-seed stale data.
  const [sessions, setSessionsRaw] = useState<AISession[]>(() => latestAISessionsSnapshot ?? []);
  // Issue #4125 review P2②: flips true when the boot load settles. The
  // active-pointer validation effect waits for it — the initially-empty
  // in-memory session array must never null the persisted pointers.
  const [sessionsHydrated, setSessionsHydrated] = useState(() => isAiSessionsHydrationComplete());
  // An explicit empty array is authoritative, even if the backup is stale.
  // Only a missing or corrupt store can be restored from disk.
  useEffect(() => {
    window.addEventListener('beforeunload', flushBackupMirror);
    return () => window.removeEventListener('beforeunload', flushBackupMirror);
  }, []);
  useEffect(() => {
    let cancelled = false;
    let cleanupAfterHydration = false;
    void (async () => {
      try {
        // 1. IndexedDB (primary) → one-time legacy localStorage migration.
        const diskOnlyIds = new Set(localStorageAdapter.read<string[]>(STORAGE_KEY_AI_SESSIONS_DISK_OVERFLOW) ?? []);
        setAiSessionsBackupRecoveryPending(diskOnlyIds.size > 0);
        const boot = await loadOrMigrateAiSessions(
          async () => {
            // Legacy retention split history between the primary key, JSON
            // chunks, and explicitly marked disk-only records. Resolve all
            // slices before the one-shot migration records completion.
            const chunks: string[] = [];
            for (let index = 0; ; index += 1) {
              const key = index === 0 ? STORAGE_KEY_AI_SESSIONS_OVERFLOW : `${STORAGE_KEY_AI_SESSIONS_OVERFLOW}_${index + 1}`;
              const chunk = localStorageAdapter.readString(key);
              if (chunk == null) break;
              chunks.push(chunk);
            }
            let legacy = mergeImportedSessions(
              readLiveSessionsArray(chunks.join('')),
              readLiveSessionsArray(localStorageAdapter.readString(STORAGE_KEY_AI_SESSIONS)),
            );
            if (diskOnlyIds.size > 0) {
              try {
                const backup = await getAIBridge()?.aiSessionsBackupReadLatest?.();
                if (backup?.ok) {
                  legacy = mergeImportedSessions(
                    (parseBackupSessions(backup.json) ?? []).filter(session => diskOnlyIds.has(session.id)),
                    legacy,
                  );
                }
              } catch (error) {
                console.warn('[AIState] Disk-only session recovery failed; migration will retry on the next boot:', error);
              }
            }
            return JSON.stringify(legacy);
          },
          [...diskOnlyIds],
        );
        setAiSessionsBackupRecoveryPending(boot.migrationPending);
        if (cancelled) return;
        if (boot.idbFailed && boot.sessions.length > 0) {
          // Issue #4125 review P2①: the legacy set is not in IndexedDB yet.
          // Persist it best-effort (one re-open retry) BEFORE seeding the
          // diff baseline; if the store is still unreachable, leave the
          // baseline unset so the next edit performs a full write instead of
          // a diff that would drop the un-persisted sessions after IndexedDB
          // recovers.
          try {
            const db = await openAiSessionsIdb();
            if (!cancelled) {
              await idbPutSessions(db, boot.sessions);
              await idbPutMeta(db, AI_SESSIONS_META_SCHEMA_VERSION_KEY, AI_SESSIONS_IDB_VERSION);
              await idbPutMeta(db, AI_SESSIONS_META_LAST_WRITE_KEY, Date.now());
              publishAiSessionsIdbChange();
              seedLastPersistedSessions(boot.sessions);
            }
          } catch (error) {
            console.warn(
              '[AIState] Could not persist the legacy sessions after an IndexedDB failure;'
              + ' the diff baseline stays unset so the next edit rewrites every record:',
              error,
            );
          }
        } else {
          seedLastPersistedSessions(boot.sessions);
        }

        // Restore the mirrored active-pointer map when the localStorage key
        // is missing (fresh profile restored from IndexedDB).
        if (localStorageAdapter.readString(STORAGE_KEY_AI_ACTIVE_SESSION_MAP) == null) {
          const mirrored = await readActiveSessionMapFromIdb();
          if (cancelled) return;
          if (mirrored && Object.keys(mirrored).length > 0
            && localStorageAdapter.readString(STORAGE_KEY_AI_ACTIVE_SESSION_MAP) == null) {
            localStorageAdapter.write(STORAGE_KEY_AI_ACTIVE_SESSION_MAP, mirrored);
            setLatestAIActiveSessionMapSnapshot(mirrored);
            setActiveSessionIdMapRaw(mirrored);
          }
        }

        const bootSessions = boot.sessions;
        if (bootSessions.length > 0) {
          const live = latestAISessionsSnapshot ?? sessionsRef.current;
          if (live.length > 0) {
            // Sessions were created before the async load finished: merge
            // (live records win by id) instead of clobbering either side.
            const byId = new Map(bootSessions.map(session => [session.id, session]));
            for (const session of live) byId.set(session.id, session);
            const merged = Array.from(byId.values())
              .sort((a, b) => (b.updatedAt ?? 0) - (a.updatedAt ?? 0));
            setLatestAISessionsSnapshot(merged);
            sessionsRef.current = merged;
            setSessionsRaw(merged);
            writeSessionsForStorage(merged);
            return;
          }
          setLatestAISessionsSnapshot(bootSessions);
          sessionsRef.current = bootSessions;
          setSessionsRaw(bootSessions);
          scheduleBackupMirror(JSON.stringify(bootSessions));
          cleanupAfterHydration = true;
          return;
        }

        // A previously initialized empty IDB is a committed deletion. An
        // incomplete migration must retry only its marked disk-only records.
        if (boot.authoritativeEmpty || boot.migrationPending) return;

        // 2. Uninitialized store (and no legacy data to migrate): the #4018 disk
        // backup remains the last restore step. Only when the legacy store
        // is also missing or corrupt — a valid empty legacy array is an
        // intentional wipe and stays authoritative.
        if (!isMissingOrCorruptSessionsStore(localStorageAdapter.readString(STORAGE_KEY_AI_SESSIONS))) {
          return;
        }
        const bridge = getAIBridge();
        if (!bridge?.aiSessionsBackupReadLatest) return;
        const backup = await bridge.aiSessionsBackupReadLatest?.();
        if (cancelled || !backup?.ok) return;
        // Re-check after the async gap: a session may have been created
        // while the backup was being read; never restore over live state.
        // Cover persisted storage and in-memory snapshot/React state —
        // createSession updates the snapshot before the debounced disk write.
        if ((latestAISessionsSnapshot?.length ?? 0) > 0) return;
        if (sessionsRef.current.length > 0) return;
        // Issue #4125 review P2③: one open retry already happened inside
        // the boot load. If the store is still unopenable, do not let the
        // recheck rejection reach the outer catch — the disk backup below
        // is the recovery source.
        try {
          if ((await idbGetAllSessions()).length > 0) return;
        } catch (error) {
          console.warn(
            '[AIState] IndexedDB recheck failed during the disk-backup restore;'
            + ' applying the newest backup generation as the recovery source:',
            error,
          );
        }
        if (!isMissingOrCorruptSessionsStore(localStorageAdapter.readString(STORAGE_KEY_AI_SESSIONS))) {
          return;
        }
        const syncEnabled = !!localStorageAdapter.read<{ enabled?: boolean }>(STORAGE_KEY_CLOUD_SYNC_AI_SESSIONS)?.enabled;
        const restored = prepareRestoredSessions(parseBackupSessions(backup.json) ?? [], syncEnabled);
        if (restored.length === 0) return;
        // Apply restore synchronously (not inside a setState updater). A
        // deferred updater would leave didRestore false and skip dangling
        // marking even when the records later land in React state.
        setLatestAISessionsSnapshot(restored);
        writeSessionsForStorage(restored);
        emitAIStateChanged(STORAGE_KEY_AI_SESSIONS);
        cleanupAfterHydration = true;
        const nextSessions = latestAISessionsSnapshot ?? restored;
        sessionsRef.current = nextSessions;
        setSessionsRaw(nextSessions);
        setActiveSessionIdMapRaw(
          latestAIActiveSessionMapSnapshot
            ?? localStorageAdapter.read<Record<string, string | null>>(STORAGE_KEY_AI_ACTIVE_SESSION_MAP)
            ?? {},
        );
        console.info(
          `[AIState] Restored ${nextSessions.length} AI session(s) from the disk backup.`,
        );
      } catch (error) {
        // Boot load must never break startup — but it must not vanish
        // silently either (issue #4125 review P2③).
        console.warn('[AIState] AI session boot load failed:', error);
      } finally {
        markAiSessionsHydrationComplete();
        if (!cancelled) {
          // Maintenance may have mounted before hydration with unchanged live
          // targets. Replay it now against the authoritative boot history.
          if (cleanupAfterHydration) {
            cleanupOrphanedAISessions(latestAIActiveTargetIdsSnapshot);
            const nextSessions = latestAISessionsSnapshot ?? sessionsRef.current;
            sessionsRef.current = nextSessions;
            setSessionsRaw(nextSessions);
          }
          setSessionsHydrated(true);
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);
  // Ref that always holds the latest sessions for use inside debounced callbacks
  const sessionsRef = useRef(sessions);
  useEffect(() => {
    sessionsRef.current = latestAISessionsSnapshot ?? sessions;
  }, [sessions]);
  // Per-scope active session: keyed by `${scopeType}:${scopeTargetId}`
  const [activeSessionIdMap, setActiveSessionIdMapRaw] = useState<Record<string, string | null>>(() =>
    latestAIActiveSessionMapSnapshot
      ?? localStorageAdapter.read<Record<string, string | null>>(STORAGE_KEY_AI_ACTIVE_SESSION_MAP)
      ?? {}
  );
  // Per-scope draft/view state is intentionally memory-only so a relaunch
  // does not restore stale composer input or panel intent against new history.
  const [draftsByScope, setDraftsByScopeRaw] = useState<DraftsByScope>(() =>
    latestAIDraftsByScopeSnapshot ?? {}
  );
  const [panelViewByScope, setPanelViewByScopeRaw] = useState<PanelViewByScope>(() =>
    latestAIPanelViewByScopeSnapshot ?? {}
  );

  // Per-agent model selection: remembers last selected model per agent
  const [agentModelMap, setAgentModelMapRaw] = useState<Record<string, string>>(() =>
    localStorageAdapter.read<Record<string, string>>(STORAGE_KEY_AI_AGENT_MODEL_MAP) ?? {}
  );
  const agentModelMapRef = useRef(agentModelMap);
  useEffect(() => {
    agentModelMapRef.current = agentModelMap;
  }, [agentModelMap]);
  // Per-agent provider override: remembers which provider config each agent
  // should bind to. Falls back to the global `activeProviderId` when an agent
  // has no entry. Used so that e.g. Catty Agent can stay on DeepSeek while
  // a Claude/Codex run continues on its existing provider.
  const [agentProviderMap, setAgentProviderMapRaw] = useState<Record<string, string>>(() =>
    localStorageAdapter.read<Record<string, string>>(STORAGE_KEY_AI_AGENT_PROVIDER_MAP) ?? {}
  );
  // Mirror for non-functional reads inside removeProvider — needed to know
  // which agents were bound to the deleted provider so we can also drop
  // their saved model ids (those ids belonged to the now-missing provider).
  const agentProviderMapRef = useRef(agentProviderMap);
  useEffect(() => {
    agentProviderMapRef.current = agentProviderMap;
  }, [agentProviderMap]);
  const [agentThinkingMap, setAgentThinkingMapRaw] = useState<Record<string, string>>(() =>
    localStorageAdapter.read<Record<string, string>>(STORAGE_KEY_AI_AGENT_THINKING_MAP) ?? {}
  );
  const [agentMidTurnDeliveryMap, setAgentMidTurnDeliveryMapRaw] = useState<Record<string, AIMidTurnDeliveryMode>>(() =>
    normalizeAgentMidTurnDeliveryMap(localStorageAdapter.read(STORAGE_KEY_AI_AGENT_MID_TURN_DELIVERY_MAP))
  );

  const handleRemoveProviderReferences = useCallback((id: string) => {
    const cleanup = removeProviderReferences(
      id,
      agentProviderMapRef.current,
      agentModelMapRef.current,
    );
    if (cleanup.providerMapChanged) {
      localStorageAdapter.write(STORAGE_KEY_AI_AGENT_PROVIDER_MAP, cleanup.agentProviderMap);
      setAgentProviderMapRaw(cleanup.agentProviderMap);
    }
    if (cleanup.modelMapChanged) {
      localStorageAdapter.write(STORAGE_KEY_AI_AGENT_MODEL_MAP, cleanup.agentModelMap);
      setAgentModelMapRaw(cleanup.agentModelMap);
    }
  }, []);

  const {
    providers,
    setProviders,
    addProvider,
    updateProvider,
    removeProvider,
    activeProviderId,
    setActiveProviderId,
    activeModelId,
    setActiveModelId,
    activeProvider,
    globalPermissionMode,
    setGlobalPermissionMode,
    toolIntegrationMode,
    setToolIntegrationMode,
    externalAgents,
    setExternalAgents,
    defaultAgentId,
    setDefaultAgentId,
    commandBlocklist,
    setCommandBlocklist,
    commandTimeout,
    setCommandTimeout,
    responseIdleTimeout,
    setResponseIdleTimeout,
    maxIterations,
    setMaxIterations,
    toolOutputMaxChars,
    setToolOutputMaxChars,
    webSearchConfig,
    setWebSearchConfig,
    quickMessages,
    setQuickMessages,
    autoLlmTitle,
    setAutoLlmTitle,
    titleModel,
    setTitleModel,
  } = useSharedAISettingsState({
    ignoreInvalidPermissionModeOnStorage: true,
    onRemoveProvider: handleRemoveProviderReferences,
  });

  const providersRef = useRef(providers);
  providersRef.current = providers;
  const activeProviderIdRef = useRef(activeProviderId);
  activeProviderIdRef.current = activeProviderId;
  const activeModelIdRef = useRef(activeModelId);
  activeModelIdRef.current = activeModelId;
  const autoLlmTitleRef = useRef(autoLlmTitle);
  autoLlmTitleRef.current = autoLlmTitle;
  const titleModelRef = useRef(titleModel);
  titleModelRef.current = titleModel;
  const generateSessionTitleRef = useRef(options?.generateSessionTitle);
  generateSessionTitleRef.current = options?.generateSessionTitle;
  const pendingCreatedSessionIdsRef = useRef<Set<string>>(new Set());
  const titleAbortControllersRef = useRef<Map<string, AbortController>>(new Map());
  useEffect(() => {
    for (const session of sessions) {
      pendingCreatedSessionIdsRef.current.delete(session.id);
    }
  }, [sessions]);

  useEffect(() => {
    if (latestAISessionsSnapshot === null) setLatestAISessionsSnapshot(sessions);
  }, [sessions]);

  useEffect(() => {
    setLatestAIActiveSessionMapSnapshot(activeSessionIdMap);
    // Do not overwrite the IndexedDB fallback with the initial empty
    // state before the boot effect has a chance to read it.
    if (sessionsHydrated) void mirrorActiveSessionMapToIdb(activeSessionIdMap);
  }, [activeSessionIdMap, sessionsHydrated]);

  useEffect(() => {
    setLatestAIDraftsByScopeSnapshot(draftsByScope);
  }, [draftsByScope]);

  useEffect(() => {
    setLatestAIPanelViewByScopeSnapshot(panelViewByScope);
  }, [panelViewByScope]);

  useEffect(() => {
    // Issue #4125 review P2②: before boot hydration settles, `sessions` is
    // the initially-empty in-memory array; validating pointers against it
    // would null every pointer and break workspace restore. No pointer
    // writes before hydration completes.
    if (!sessionsHydrated) return;
    const validSessionIds = new Set<string>(sessions.map((session) => session.id));
    let changed = false;
    const nextActiveSessionIdMap: Record<string, string | null> = {};

    for (const [scopeKey, sessionId] of Object.entries(activeSessionIdMap) as Array<[string, string | null]>) {
      const nextSessionId = sessionId && validSessionIds.has(sessionId) ? sessionId : null;
      nextActiveSessionIdMap[scopeKey] = nextSessionId;
      if (nextSessionId !== sessionId) {
        changed = true;
      }
    }

    if (changed) {
      setLatestAIActiveSessionMapSnapshot(nextActiveSessionIdMap);
      localStorageAdapter.write(STORAGE_KEY_AI_ACTIVE_SESSION_MAP, nextActiveSessionIdMap);
      setActiveSessionIdMapRaw(nextActiveSessionIdMap);
      emitAIStateChanged(STORAGE_KEY_AI_ACTIVE_SESSION_MAP);
    }

    setPanelViewByScopeRaw((prev) => {
      const next = pruneStaleSessionPanelViews(prev, validSessionIds);
      if (next === prev) {
        return prev;
      }
      setLatestAIPanelViewByScopeSnapshot(next);
      emitAIStateChanged(AI_STATE_CHANGED_PANEL_VIEW_BY_SCOPE);
      return next;
    });
  }, [sessions, activeSessionIdMap, sessionsHydrated]);

  const setActiveSessionId = useCallback((scopeKey: string, id: string | null) => {
    // React can defer a functional updater. Persist the selection from
    // the synchronous snapshot so batched selections cannot miss a write.
    const current = latestAIActiveSessionMapSnapshot
      ?? localStorageAdapter.read<Record<string, string | null>>(STORAGE_KEY_AI_ACTIVE_SESSION_MAP)
      ?? {};
    if (current[scopeKey] === id) return;

    const next = { ...current, [scopeKey]: id };
    setLatestAIActiveSessionMapSnapshot(next);
    localStorageAdapter.write(STORAGE_KEY_AI_ACTIVE_SESSION_MAP, next);
    setActiveSessionIdMapRaw(next);
    emitAIStateChanged(STORAGE_KEY_AI_ACTIVE_SESSION_MAP);
  }, []);

  const setPanelViewByScope = useCallback((value: PanelViewByScope | ((prev: PanelViewByScope) => PanelViewByScope)) => {
    let nextPanelViewByScope: PanelViewByScope | null = null;

    setPanelViewByScopeRaw((prev) => {
      const next = typeof value === 'function' ? value(prev) : value;
      if (next === prev) return prev;
      nextPanelViewByScope = next;
      return next;
    });

    if (!nextPanelViewByScope) return;

    setLatestAIPanelViewByScopeSnapshot(nextPanelViewByScope);
    emitAIStateChanged(AI_STATE_CHANGED_PANEL_VIEW_BY_SCOPE);
  }, []);

  const setAgentModel = useCallback((agentId: string, modelId: string) => {
    setAgentModelMapRaw(prev => {
      if (prev[agentId] === modelId) return prev;
      const next = { ...prev, [agentId]: modelId };
      localStorageAdapter.write(STORAGE_KEY_AI_AGENT_MODEL_MAP, next);
      return next;
    });
  }, []);

  const setAgentProvider = useCallback((agentId: string, providerId: string) => {
    setAgentProviderMapRaw(prev => {
      // Empty string clears the per-agent override and lets the agent fall
      // back to the global `activeProviderId`.
      if (providerId) {
        if (prev[agentId] === providerId) return prev;
        const next = { ...prev, [agentId]: providerId };
        localStorageAdapter.write(STORAGE_KEY_AI_AGENT_PROVIDER_MAP, next);
        return next;
      }
      if (!(agentId in prev)) return prev;
      const next = { ...prev };
      delete next[agentId];
      localStorageAdapter.write(STORAGE_KEY_AI_AGENT_PROVIDER_MAP, next);
      return next;
    });
  }, []);

  const setAgentThinking = useCallback((agentId: string, thinkingLevel: string) => {
    setAgentThinkingMapRaw((prev) => {
      if (thinkingLevel) {
        if (prev[agentId] === thinkingLevel) return prev;
        const next = { ...prev, [agentId]: thinkingLevel };
        localStorageAdapter.write(STORAGE_KEY_AI_AGENT_THINKING_MAP, next);
        return next;
      }
      if (!(agentId in prev)) return prev;
      const next = { ...prev };
      delete next[agentId];
      localStorageAdapter.write(STORAGE_KEY_AI_AGENT_THINKING_MAP, next);
      return next;
    });
  }, []);

  const setAgentMidTurnDeliveryMode = useCallback((agentId: string, mode: AIMidTurnDeliveryMode) => {
    if (!agentId) return;
    setAgentMidTurnDeliveryMapRaw((prev) => {
      if (prev[agentId] === mode) return prev;
      const next: Record<string, AIMidTurnDeliveryMode> = { ...prev, [agentId]: mode };
      localStorageAdapter.write(STORAGE_KEY_AI_AGENT_MID_TURN_DELIVERY_MAP, next);
      emitAIStateChanged(STORAGE_KEY_AI_AGENT_MID_TURN_DELIVERY_MAP);
      return next;
    });
  }, []);

  const setHostPermissions = useCallback((value: HostAIPermission[] | ((prev: HostAIPermission[]) => HostAIPermission[])) => {
    setHostPermissionsRaw(prev => {
      const next = typeof value === 'function' ? value(prev) : value;
      localStorageAdapter.write(STORAGE_KEY_AI_HOST_PERMISSIONS, next);
      return next;
    });
  }, []);

  // ── Cross-window sync via storage events ──
  // Shared AI settings sync is handled by useSharedAISettingsState; this
  // listener handles session/agent/host-permission keys owned by useAIState.
  useEffect(() => {
    const handleStorage = (e: StorageEvent) => {
      try {
        const key = e.key;
        switch (key) {
          case STORAGE_KEY_AI_HOST_PERMISSIONS: {
            const perms = localStorageAdapter.read<HostAIPermission[]>(STORAGE_KEY_AI_HOST_PERMISSIONS);
            if (perms != null && !Array.isArray(perms)) {
              console.warn('[useAIState] Cross-window sync: AI_HOST_PERMISSIONS is not an array, skipping');
              break;
            }
            setHostPermissionsRaw(perms ?? []);
            break;
          }
          case STORAGE_KEY_AI_SESSIONS: {
            // Session writes no longer land in localStorage (issue #4123);
            // the cross-window signal is the IndexedDB change channel and the
            // storage event only fires as a legacy fallback.
            const nextSessions = getPersistedAiSessionsSnapshot();
            setLatestAISessionsSnapshot(nextSessions);
            setSessionsRaw(nextSessions);
            break;
          }
          case STORAGE_KEY_AI_AGENT_MODEL_MAP:
            setAgentModelMapRaw(localStorageAdapter.read<Record<string, string>>(STORAGE_KEY_AI_AGENT_MODEL_MAP) ?? {});
            break;
          case STORAGE_KEY_AI_AGENT_PROVIDER_MAP:
            setAgentProviderMapRaw(localStorageAdapter.read<Record<string, string>>(STORAGE_KEY_AI_AGENT_PROVIDER_MAP) ?? {});
            break;
          case STORAGE_KEY_AI_AGENT_THINKING_MAP:
            setAgentThinkingMapRaw(localStorageAdapter.read<Record<string, string>>(STORAGE_KEY_AI_AGENT_THINKING_MAP) ?? {});
            break;
          case STORAGE_KEY_AI_AGENT_MID_TURN_DELIVERY_MAP:
            setAgentMidTurnDeliveryMapRaw(
              normalizeAgentMidTurnDeliveryMap(localStorageAdapter.read(STORAGE_KEY_AI_AGENT_MID_TURN_DELIVERY_MAP)),
            );
            break;
          case STORAGE_KEY_AI_ACTIVE_SESSION_MAP: {
            const nextActiveSessionIdMap =
              localStorageAdapter.read<Record<string, string | null>>(STORAGE_KEY_AI_ACTIVE_SESSION_MAP) ?? {};
            setLatestAIActiveSessionMapSnapshot(nextActiveSessionIdMap);
            setActiveSessionIdMapRaw(nextActiveSessionIdMap);
            break;
          }
        }
      } catch (err) {
        console.warn('[useAIState] Cross-window sync: failed to process storage event for key', e.key, err);
      }
    };
    window.addEventListener('storage', handleStorage);
    const handleLocalStateChanged = (event: Event) => {
      const key = (event as CustomEvent<{ key?: string }>).detail?.key;
      if (!key) return;
      switch (key) {
        case STORAGE_KEY_AI_SESSIONS:
          setSessionsRaw(
            latestAISessionsSnapshot
              ?? getPersistedAiSessionsSnapshot(),
          );
          return;
        case STORAGE_KEY_AI_ACTIVE_SESSION_MAP:
          setActiveSessionIdMapRaw(
            latestAIActiveSessionMapSnapshot
              ?? localStorageAdapter.read<Record<string, string | null>>(STORAGE_KEY_AI_ACTIVE_SESSION_MAP)
              ?? {},
          );
          return;
        case AI_STATE_CHANGED_DRAFTS_BY_SCOPE:
          setDraftsByScopeRaw(latestAIDraftsByScopeSnapshot ?? {});
          return;
        case AI_STATE_CHANGED_PANEL_VIEW_BY_SCOPE:
          setPanelViewByScopeRaw(latestAIPanelViewByScopeSnapshot ?? {});
          return;
        default:
          handleStorage({ key } as StorageEvent);
      }
    };
    window.addEventListener(AI_STATE_CHANGED_EVENT, handleLocalStateChanged);
    return () => {
      window.removeEventListener('storage', handleStorage);
      window.removeEventListener(AI_STATE_CHANGED_EVENT, handleLocalStateChanged);
    };
  }, []);

  // Cross-window AI session sync: session writes land in IndexedDB now, so
  // the localStorage `storage` event no longer fires for them. Other windows
  // announce their writes on a BroadcastChannel; the receiver reloads the
  // store from IndexedDB.
  useEffect(() => subscribeAiSessionsIdbChange(() => {
    void (async () => {
      try {
        const next = await idbGetAllSessions();
        if (next.length === 0) {
          if (!isAiSessionsHydrationComplete()) return;
          // Issue #4125 review P2④: after hydration an empty store is an
          // intentional cross-window deletion — adopt it instead of keeping
          // the deleted session alive locally (its next edit would
          // resurrect it). The pointer-validation effect clears the
          // now-stale pointers. Only the pre-hydration window keeps the
          // early-return: the boot load owns the store view until it
          // settles.
          setLatestAISessionsSnapshot([]);
          seedLastPersistedSessions([]);
          setSessionsRaw([]);
          return;
        }
        setLatestAISessionsSnapshot(next);
        seedLastPersistedSessions(next);
        setSessionsRaw(next);
      } catch {
        // Cross-window refresh is best-effort.
      }
    })();
  }), []);

  // ── Session CRUD ──
  const persistSessions = useCallback((next: AISession[], deletedSessionIds?: readonly string[]) => {
    writeSessionsForStorage(next, { deletedSessionIds });
  }, []);

  // Debounced version of persistSessions for high-frequency updates (e.g. streaming)
  const persistTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const mountedRef = useRef(true);

  // Commit against the shared session snapshot at the time of the mutation.
  // Only the render is batched. A title result or another message arriving
  // in the same batch must see every earlier mutation, including other chats.
  const mutateSessions = useCallback((update: (current: AISession[]) => AISession[]) => {
    if (!mountedRef.current) return;
    const current = latestAISessionsSnapshot ?? sessionsRef.current;
    const next = update(current);
    if (next === current) return;
    setLatestAISessionsSnapshot(next);
    sessionsRef.current = next;
    setSessionsRaw(next);
  }, []);

  const debouncedPersistSessions = useCallback(() => {
    if (persistTimerRef.current) clearTimeout(persistTimerRef.current);
    persistTimerRef.current = setTimeout(() => {
      if (!mountedRef.current) return; // Skip writes after unmount
      writeSessionsForStorage(sessionsRef.current);
      persistTimerRef.current = null;
    }, 500);
  }, []);

  // Flush pending debounced writes on unmount
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (persistTimerRef.current) {
        clearTimeout(persistTimerRef.current);
        persistTimerRef.current = null;
        persistSessions(sessionsRef.current);
      }
    };
  }, [persistSessions]);

  // "Fork from here": copy the conversation up to a completed assistant
  // response into a new session and make it the scope's active chat. The
  // original session stays untouched in history. Pure boundary validation and
  // plan building live in domain/aiSessionFork; the fork has no original
  // external session id or pending-turn state. Per-message replay metadata is
  // preserved; output handles and running jobs remain owned by the source.
  // Null is returned when the boundary is not forkable.
  // `viewingScope` is the panel scope the fork was requested from; the branch
  // is created there so the fork is active and visible in the very scope that
  // is viewing it, even when the source session carries a stale scope (e.g. a
  // terminal chat resumed in a reconnected terminal or a merged workspace).
  const forkSessionFromMessage = useCallback(async (
    sessionId: string,
    messageId: string,
    viewingScope?: Pick<AISessionScope, 'type' | 'targetId'>,
  ): Promise<AISession | null> => {
    const source = sessionsRef.current.find(s => s.id === sessionId);
    if (!source) return null;
    const plan = planSessionFork(source, messageId);
    if (!plan.ok) return null;
    const now = Date.now();
    const fork: AISession = {
      id: `ai_${now}_${Math.random().toString(36).slice(2, 8)}`,
      title: plan.title,
      titleUpdatedAt: now,
      agentId: source.agentId,
      scopeLabel: source.scopeLabel,
      scopeOrigin: getAiSessionScopeOrigin(source),
      scope: {
        ...source.scope,
        // Host membership stays with the source (the messages were produced
        // there); the scope the fork belongs to is the viewing scope.
        ...(viewingScope ? { type: viewingScope.type, targetId: viewingScope.targetId } : {}),
        hostIds: source.scope.hostIds ? [...source.scope.hostIds] : undefined,
      },
      messages: plan.messages,
      createdAt: now,
      updatedAt: now,
    };
    // Keep the source workspace name when the fork stays in that workspace;
    // a fork into a different/terminal scope must not inherit a stale name.
    if (
      source.workspaceNameSnapshot
      && (!viewingScope || (viewingScope.type === 'workspace' && viewingScope.targetId === source.scope.targetId))
    ) {
      fork.workspaceNameSnapshot = source.workspaceNameSnapshot;
    }
    if (plan.contextCompaction) {
      fork.contextCompaction = plan.contextCompaction;
    }
    mutateSessions(prev => {
      // Keep the source alongside its branch within the existing history limit.
      const next = [fork, { ...source, updatedAt: now }, ...prev.filter(session => session.id !== source.id)];
      persistSessions(next);
      return next;
    });
    const scopeKey = `${fork.scope.type}:${fork.scope.targetId ?? ''}`;
    setActiveSessionId(scopeKey, fork.id);
    return fork;
  }, [mutateSessions, persistSessions, setActiveSessionId]);

  const createSession = useCallback((
    scope: AISessionScope,
    agentId?: string,
    workspaceNameSnapshot?: string,
    scopeLabel?: string,
  ): AISession => {
    const now = Date.now();
    const session: AISession = {
      id: `ai_${now}_${Math.random().toString(36).slice(2, 8)}`,
      title: 'New Chat',
      titleUpdatedAt: now,
      agentId: agentId || defaultAgentId,
      scope,
      ...(scopeLabel ? { scopeLabel } : {}),
      ...(scope.type === 'workspace' && workspaceNameSnapshot
        ? { workspaceNameSnapshot }
        : {}),
      messages: [],
      createdAt: now,
      updatedAt: now,
    };
    pendingCreatedSessionIdsRef.current.add(session.id);
    mutateSessions(prev => {
      const next = [session, ...prev];
      persistSessions(next);
      return next;
    });
    const scopeKey = `${scope.type}:${scope.targetId ?? ''}`;
    setActiveSessionId(scopeKey, session.id);
    return session;
  }, [mutateSessions, defaultAgentId, persistSessions, setActiveSessionId]);

  // Non-destructive "undo last turn": branch the session at the boundary
  // before the latest user message and keep the original in history intact.
  // Returns the new branch id plus the undone user message for the composer.
  const undoLastTurnInSession = useCallback(async (
    sessionId: string,
    viewingScope?: Pick<AISessionScope, 'type' | 'targetId'>,
  ): Promise<{
    sessionId: string;
    restored: UndoLastTurnRestoredDraft;
  } | null> => {
    const nextId = `ai_${Date.now()}_${Math.random().toString(36).slice(2, 8)}`;
    const source = sessionsRef.current.find(s => s.id === sessionId);
    if (!source) return null;
    const result = buildUndoLastTurnBranch(source, { newId: nextId, now: Date.now() });
    if (!result) return null;

    const branched = result.session;
    // Like Fork, Undo belongs to the panel viewing the source, which may have
    // resumed a chat from a closed terminal or inherited it after a merge.
    if (viewingScope) {
      branched.scope = { ...branched.scope, ...viewingScope };
    }
    mutateSessions(prev => {
      // Keep both recently used chats within the existing history limit.
      const next = [branched, { ...source, updatedAt: branched.updatedAt }, ...prev.filter(session => session.id !== source.id)];
      persistSessions(next);
      return next;
    });
    const scopeKey = `${branched.scope.type}:${branched.scope.targetId ?? ''}`;
    setActiveSessionId(scopeKey, branched.id);
    return { sessionId: branched.id, restored: result.restored };
  }, [mutateSessions, persistSessions, setActiveSessionId]);

  const deleteSession = useCallback((sessionId: string, scopeKey?: string) => {
    pendingCreatedSessionIdsRef.current.delete(sessionId);
    const pendingTitleController = titleAbortControllersRef.current.get(sessionId);
    if (pendingTitleController) {
      titleAbortControllersRef.current.delete(sessionId);
      pendingTitleController.abort();
    }
    cleanupDeletedAIChatSessions([sessionId]);
    clearSessionMessageQueue(sessionId);
    if (persistTimerRef.current) {
      clearTimeout(persistTimerRef.current);
      persistTimerRef.current = null;
    }
    mutateSessions(prev => {
      const next = prev.filter(s => s.id !== sessionId);
      persistSessions(next, [sessionId]);
      return next;
    });
    if (scopeKey) {
      setActiveSessionIdMapRaw(prev => {
        if (prev[scopeKey] === sessionId) {
          const next = { ...prev, [scopeKey]: null };
          setLatestAIActiveSessionMapSnapshot(next);
          localStorageAdapter.write(STORAGE_KEY_AI_ACTIVE_SESSION_MAP, next);
          emitAIStateChanged(STORAGE_KEY_AI_ACTIVE_SESSION_MAP);
          return next;
        }
        return prev;
      });
      setPanelViewByScopeRaw((prev) => {
        const currentPanelView = prev[scopeKey];
        if (currentPanelView?.mode !== 'session' || currentPanelView.sessionId !== sessionId) {
          return prev;
        }
        const next = setDraftView(prev, scopeKey);
        if (next === prev) {
          return prev;
        }
        setLatestAIPanelViewByScopeSnapshot(next);
        emitAIStateChanged(AI_STATE_CHANGED_PANEL_VIEW_BY_SCOPE);
        return next;
      });
    }
  }, [mutateSessions, persistSessions]);

  const deleteSessionsByTarget = useCallback((scopeType: 'terminal' | 'workspace', targetId: string) => {
    const removedSessionIds = sessionsRef.current
      .filter(s => s.scope.type === scopeType && s.scope.targetId === targetId)
      .map(s => s.id);
    for (const removedId of removedSessionIds) {
      pendingCreatedSessionIdsRef.current.delete(removedId);
      const pendingTitleController = titleAbortControllersRef.current.get(removedId);
      if (pendingTitleController) {
        titleAbortControllersRef.current.delete(removedId);
        pendingTitleController.abort();
      }
    }
    cleanupDeletedAIChatSessions(removedSessionIds);
    for (const removedId of removedSessionIds) {
      clearSessionMessageQueue(removedId);
    }
    if (persistTimerRef.current) {
      clearTimeout(persistTimerRef.current);
      persistTimerRef.current = null;
    }
    mutateSessions(prev => {
      const next = prev.filter(s => {
        return !(s.scope.type === scopeType && s.scope.targetId === targetId);
      });
      persistSessions(next, removedSessionIds);
      return next;
    });
    const scopeKey = `${scopeType}:${targetId}`;
    setActiveSessionIdMapRaw(prev => {
      if (prev[scopeKey] != null) {
        const next = { ...prev, [scopeKey]: null };
        setLatestAIActiveSessionMapSnapshot(next);
        localStorageAdapter.write(STORAGE_KEY_AI_ACTIVE_SESSION_MAP, next);
        emitAIStateChanged(STORAGE_KEY_AI_ACTIVE_SESSION_MAP);
        return next;
      }
      return prev;
    });
  }, [mutateSessions, persistSessions]);

  const updateSessionTitle = useCallback((sessionId: string, title: string, origin: 'user' | 'automatic' = 'user') => {
    // Manual rename supersedes any in-flight automatic title generation.
    const pendingTitleController = titleAbortControllersRef.current.get(sessionId);
    if (pendingTitleController) {
      titleAbortControllersRef.current.delete(sessionId);
      pendingTitleController.abort();
    }
    mutateSessions(prev => {
      const now = Date.now();
      const next = origin === 'automatic'
        ? applySessionTitleIfCurrent(prev, sessionId, title, undefined, now).sessions
        : prev.map(s => s.id === sessionId ? {
            ...s,
            title,
            titleUpdatedAt: Math.max(now, (s.titleUpdatedAt ?? 0) + 1),
            userTitleUpdatedAt: Math.max(now, (s.userTitleUpdatedAt ?? 0) + 1),
            updatedAt: now,
          } : s);
      persistSessions(next);
      return next;
    });
  }, [mutateSessions, persistSessions]);

  /**
   * Auto-title a session if it still carries the placeholder title. Writes a
   * deterministic fallback immediately, then (when enabled and a model is
   * configured) upgrades it with a one-shot LLM summary. Lives in application
   * state so panel close/reopen cannot break the in-flight lifecycle, and
   * compares against live state atomically so a user rename always wins.
   */
  const autoTitleSession = useCallback(async (
    sessionId: string,
    text: string,
    callerSignal?: AbortSignal,
  ): Promise<void> => {
    if (!sessionId) return;
    if (titleAbortControllersRef.current.has(sessionId)) return;

    const snapshot = latestAISessionsSnapshot ?? sessionsRef.current;
    const existing = snapshot.find((s) => s.id === sessionId);
    if (existing && !canAutoTitleSession(existing)) return;
    if (!existing && !pendingCreatedSessionIdsRef.current.has(sessionId)) return;

    const fallback = buildFallbackTitle(text);

    // Phase 1: Atomically apply the deterministic fallback while still untitled.
    mutateSessions((prev) => {
      const result = applySessionTitleIfCurrent(prev, sessionId, fallback);
      if (!result.updated) return prev;
      persistSessions(result.sessions);
      return result.sessions;
    });

    if (!autoLlmTitleRef.current || callerSignal?.aborted) return;

    const resolvedTitleConfig = resolveEffectiveTitleModelConfig({
      titleModel: titleModelRef.current,
      providers: providersRef.current,
      activeProviderId: activeProviderIdRef.current,
      activeModelId: activeModelIdRef.current,
      agentProviderMap: agentProviderMapRef.current,
      agentModelMap: agentModelMapRef.current,
    });
    if (!resolvedTitleConfig) return;

    const requestController = new AbortController();
    titleAbortControllersRef.current.set(sessionId, requestController);
    const onCallerAbort = () => requestController.abort();
    if (callerSignal) {
      callerSignal.addEventListener('abort', onCallerAbort, { once: true });
    }

    try {
      const latestBeforeCall = (latestAISessionsSnapshot ?? sessionsRef.current)
        .find((s) => s.id === sessionId);
      if (
        latestBeforeCall
        && !canAutoTitleSession(latestBeforeCall)
        && latestBeforeCall.title !== fallback
      ) {
        return;
      }
      const sourceMessages = latestBeforeCall?.messages?.length
        ? latestBeforeCall.messages
        : (text ? [{ role: 'user' as const, content: text }] : []);
      if (sourceMessages.length === 0) return;

      const bridge = getAIBridge() as {
        aiSyncProviders?: (providers: ProviderConfig[]) => Promise<unknown>;
      } | undefined;
      if (bridge?.aiSyncProviders && providersRef.current.length > 0) {
        await bridge.aiSyncProviders(providersRef.current);
      }

      const generateTitle = generateSessionTitleRef.current
        ?? (await import('../../infrastructure/ai/sessionTitleGeneration')).generateSessionLlmTitle;

      const currentBeforeRequest = (latestAISessionsSnapshot ?? sessionsRef.current).find(s => s.id === sessionId);
      if (requestController.signal.aborted || currentBeforeRequest?.userTitleUpdatedAt !== undefined) return;

      const generated = await generateTitle(
        { messages: sourceMessages },
        {
          config: resolvedTitleConfig,
          chatSessionId: sessionId,
          signal: requestController.signal,
          language: readConfiguredUiLanguage(),
        },
      );

      if (requestController.signal.aborted || !generated || generated === fallback) {
        return;
      }

      // Phase 2: Atomically promote the LLM title only if the session still
      // exists and still holds the exact fallback title applied in Phase 1.
      if (mountedRef.current) {
        mutateSessions((prev) => {
          const result = applySessionTitleIfCurrent(prev, sessionId, generated, fallback);
          if (!result.updated) return prev;
          persistSessions(result.sessions);
          return result.sessions;
        });
      } else {
        const current = latestAISessionsSnapshot ?? getPersistedAiSessionsSnapshot();
        const result = applySessionTitleIfCurrent(current, sessionId, generated, fallback);
        if (result.updated) {
          setLatestAISessionsSnapshot(result.sessions);
          persistSessions(result.sessions);
          emitAIStateChanged(STORAGE_KEY_AI_SESSIONS);
        }
      }
    } catch {
      // Generation never throws; fallback was already applied above.
    } finally {
      if (callerSignal) {
        callerSignal.removeEventListener('abort', onCallerAbort);
      }
      if (titleAbortControllersRef.current.get(sessionId) === requestController) {
        titleAbortControllersRef.current.delete(sessionId);
      }
    }
  }, [mutateSessions, persistSessions]);

  /**
   * Explicitly regenerate an existing chat's title with the configured LLM
   * (session-history management: no placeholder gate). The old title is the
   * expected value, so a user rename during generation still wins.
   */
  const regenerateSessionTitle = useCallback(async (sessionId: string, expectedTitle?: string, approval?: UserTitleApproval, observe?: ObserveTitleModel): Promise<RegenerateSessionTitleResult> => {
    if (!sessionId || titleAbortControllersRef.current.has(sessionId)) {
      return { status: 'busy' };
    }
    const snapshot = latestAISessionsSnapshot ?? sessionsRef.current;
    const session = snapshot.find((s) => s.id === sessionId);
    if (!session || !session.messages.some((message) =>
      (message.role === 'user' || message.role === 'assistant') && typeof message.content === 'string' && message.content.trim(),
    )) {
      return { status: 'empty' };
    }
    if (expectedTitle !== undefined && session.title !== expectedTitle) {
      return { status: 'changed', title: session.title };
    }
    if (session.userTitleUpdatedAt !== undefined
      && (!approval || approval.userTitleUpdatedAt !== session.userTitleUpdatedAt || approval.title !== session.title)) {
      return { status: 'protected' };
    }
    const resolvedTitleConfig = resolveEffectiveTitleModelConfig({
      titleModel: titleModelRef.current,
      providers: providersRef.current,
      activeProviderId: activeProviderIdRef.current,
      activeModelId: activeModelIdRef.current,
      agentProviderMap: agentProviderMapRef.current,
      agentModelMap: agentModelMapRef.current,
    });
    if (!resolvedTitleConfig) {
      return { status: 'no-model' };
    }
    const namingPreference = readTitleNamingPreference();
    const controller = new AbortController();
    titleAbortControllersRef.current.set(sessionId, controller);
    let capturedError: unknown = null;
    let noInput = false;
    try {
      observe?.({ phase: 'provider-sync' });
      const bridge = getAIBridge() as {
        aiSyncProviders?: (providers: ProviderConfig[]) => Promise<unknown>;
      } | undefined;
      if (bridge?.aiSyncProviders && providersRef.current.length > 0) {
        await bridge.aiSyncProviders(providersRef.current);
      }
      observe?.({ phase: 'prepare' });
      const generateTitle = generateSessionTitleRef.current
        ?? (await import('../../infrastructure/ai/sessionTitleGeneration')).generateSessionLlmTitle;
      const generated = await generateTitle(
        { messages: session.messages },
        {
          config: resolvedTitleConfig,
          chatSessionId: sessionId,
          signal: controller.signal,
          fallbackOnFailure: false,
          mode: 'history',
          namingPreference,
          language: readConfiguredUiLanguage(),
          onError: (err) => { capturedError = err; },
          observe: (observation) => {
            noInput = observation.phase === 'no-input';
            observe?.(observation);
          },
        },
      );
      if (controller.signal.aborted) {
        return { status: 'cancelled' };
      }
      if (!generated) {
        if (noInput) return { status: 'empty' };
        const message = capturedError instanceof Error
          ? capturedError.message
          : (capturedError ? String(capturedError) : 'Model returned an empty title');
        return { status: 'error', error: message, statusCode: getTitleRequestStatus(capturedError) };
      }
      observe?.({ phase: 'apply' });
      const current = latestAISessionsSnapshot ?? (mountedRef.current ? sessionsRef.current : getPersistedAiSessionsSnapshot());
      const currentSession = current.find((item) => item.id === sessionId);
      if (!currentSession) return { status: 'empty' };
      if (currentSession.title !== session.title) return { status: 'changed', title: currentSession.title };
      const result = applySessionTitleIfCurrent(current, sessionId, generated, session.title, Date.now(), approval);
      if (!result.updated) return { status: 'unchanged', title: currentSession.title };
      setLatestAISessionsSnapshot(result.sessions);
      persistSessions(result.sessions);
      if (mountedRef.current) {
        sessionsRef.current = result.sessions;
        setSessionsRaw(result.sessions);
      }
      emitAIStateChanged(STORAGE_KEY_AI_SESSIONS);
      return { status: 'updated', title: generated };
    } catch (error) {
      if (controller.signal.aborted) return { status: 'cancelled' };
      const message = error instanceof Error ? error.message : String(error);
      return { status: 'error', error: message, statusCode: getTitleRequestStatus(error) };
    } finally {
      if (titleAbortControllersRef.current.get(sessionId) === controller) {
        titleAbortControllersRef.current.delete(sessionId);
      }
    }
  }, [persistSessions]);

  // Issue #4015 R2: rebind a dangling chat to the panel's current scope.
  // Rewrites `scope`, clears the dangling marker and makes the chat the
  // active session of its new scope so it shows in the scoped history again.
  const rebindSessionScope = useCallback((
    sessionId: string,
    scope: { type: 'terminal' | 'workspace'; targetId: string; hostIds?: string[] },
    workspaceNameSnapshot?: string,
  ) => {
    const scopeKey = `${scope.type}:${scope.targetId}`;
    // Capture the PRE-rebind active map before rebindActiveSessionMap drops the
    // source pointers (issue #4159 round 4). After a restart the active map is
    // restored but panelViewByScope is memory-only and starts empty, so a scope
    // whose only chat is rebound has no explicit view for the round-3 purge to
    // demote. These keys are the implicit source views we must write to draft.
    const preRebindActiveSessionIdMap =
      latestAIActiveSessionMapSnapshot
        ?? localStorageAdapter.read<Record<string, string | null>>(STORAGE_KEY_AI_ACTIVE_SESSION_MAP)
        ?? {};
    mutateSessions(prev => {
      const next = prev.map(s => {
        if (s.id !== sessionId) return s;
        const { scopeDangling: _cleared, ...rest } = s;
        // Replace scope entirely (including hostIds) so history matching follows
        // the destination terminal/workspace rather than the chat's old host.
        const nextScope: AISession['scope'] = {
          type: scope.type,
          targetId: scope.targetId,
        };
        if (scope.hostIds && scope.hostIds.length > 0) {
          nextScope.hostIds = [...scope.hostIds];
        }
        // Snapshot follows the binding: keep it only for workspace scopes.
        // `rest` may still carry a stale snapshot from a previous workspace.
        const { workspaceNameSnapshot: _staleSnapshot, ...withoutSnapshot } = rest;
        return {
          ...withoutSnapshot,
          scope: nextScope,
          scopeOrigin: getAiSessionScopeOrigin(s),
          ...(scope.type === 'workspace' && workspaceNameSnapshot
            ? { workspaceNameSnapshot }
            : {}),
          updatedAt: Date.now(),
        } as AISession;
      });
      persistSessions(next);
      return next;
    });
    // Drop stale pointers that still reference this chat under its previous
    // scope key, then restore the active pointer for the new scope.
    // Compute + persist inside the updater so a deferred React setState still
    // writes the cleaned map (outer capture would stay null and skip persist).
    setActiveSessionIdMapRaw(prev => {
      const next = rebindActiveSessionMap(prev, sessionId, scopeKey);
      setLatestAIActiveSessionMapSnapshot(next);
      localStorageAdapter.write(STORAGE_KEY_AI_ACTIVE_SESSION_MAP, next);
      emitAIStateChanged(STORAGE_KEY_AI_ACTIVE_SESSION_MAP);
      return next;
    });
    // Open the rebound chat in this panel; active-map alone loses to an
    // explicit draft/session panelView that still points elsewhere. Clear any
    // SOURCE scope's view that still points at this chat first: the moved chat
    // stays rank-1 visible in the source workspace, so a surviving view would
    // let its active-session effect recreate the pointer rebindActiveSessionMap
    // just removed (follow-up turns would still use the source executor).
    // Restored sessions have no explicit source view at all (empty panel views),
    // so also demote the implicit source scopes from the PRE-rebind active map.
    // Both demotions + the destination view land in ONE updater (no intermediate
    // state where the rank-1 fallback could re-select the moved chat).
    setPanelViewByScope((prev) =>
      setSessionView(
        demoteImplicitSourceViewsForSession(
          clearSessionViewsForSession(prev, sessionId, scopeKey),
          preRebindActiveSessionIdMap,
          sessionId,
          scopeKey,
        ),
        scopeKey,
        sessionId,
      ),
    );
    // 显式重绑后立即同步更新该会话的队列与预检归属，避免旧工作区解散时覆写已重绑条目
    retargetReboundSessionQueuedMessages(sessionId, {
      type: scope.type,
      targetId: scope.targetId,
    });
  }, [mutateSessions, persistSessions, setPanelViewByScope]);

  // Manual durability escape hatch (issue #4015 follow-up): export the
  // current store to a user-chosen JSON file, or import one back in.
  // Import is an explicit action, so it may overwrite the live store.
  // With `sessionIds`, export only those chats (global session manager,
  // issue #4098 phase 4) — import merges by id, so a single-chat export
  // restores just that chat.
  const exportSessionsBackup = useCallback(async (sessionIds?: readonly string[]): Promise<string | null> => {
    const bridge = getAIBridge();
    if (!bridge?.aiSessionsBackupExport) return null;
    const source = sessionIds && sessionIds.length > 0
      ? sessionsRef.current.filter((session) => sessionIds.includes(session.id))
      : sessionsRef.current;
    const result = await bridge.aiSessionsBackupExport({
      json: JSON.stringify(source),
    });
    return result?.success ? (result.filePath ?? '') : null;
  }, []);

  const importSessionsBackup = useCallback(async (
    mode: AiSessionsImportMode = 'merge',
  ): Promise<AiSessionsImportResult | null> => {
    const bridge = getAIBridge();
    const counts: AiSessionsImportResult = { added: 0, merged: 0, replaced: 0, skipped: 0 };
    if (!bridge?.aiSessionsBackupImport) return counts;
    const result = await bridge.aiSessionsBackupImport();
    if (result?.canceled) return null;
    if (!result?.success || !result.json) return counts;
    const imported = parseBackupSessions(result.json);
    if (!imported || imported.length === 0) return counts;
    const { isAIChatSessionStreaming, stopAIChatSessionBeforeReplacement } = await import('./useAIChatStreaming');
    const importedIds = new Set(imported.map(session => session.id));
    if (mode === 'replace') {
      const before = latestAISessionsSnapshot ?? sessionsRef.current;
      if (before.some(session => importedIds.has(session.id))) {
        const backup = await bridge.aiSessionsBackupWrite?.({ json: JSON.stringify(before) });
        if (!backup?.ok) throw new Error('Unable to save AI chats before replacing them');
        await Promise.all(before.filter(session => importedIds.has(session.id))
          .map(session => stopAIChatSessionBeforeReplacement(session.id)));
      }
    }
    const plan = planAiSessionsImport(
      latestAISessionsSnapshot ?? sessionsRef.current, imported, mode, isAIChatSessionStreaming,
    );
    counts.skipped = plan.importCount;
    if (plan.changes.size === 0) return counts;
    const syncEnabled = !!localStorageAdapter.read<{ enabled?: boolean }>(STORAGE_KEY_CLOUD_SYNC_AI_SESSIONS)?.enabled;
    const next = prepareRestoredSessions(plan.sessions, syncEnabled);
    if (!writeSessionsForStorage(next)) throw new Error('Unable to save imported AI chats');
    const cleanup = resetReplacedAIChatSessions(plan.resetNativeSessions);
    sessionsRef.current = next;
    setLatestAISessionsSnapshot(next);
    setSessionsRaw(next);
    emitAIStateChanged(STORAGE_KEY_AI_SESSIONS);
    // Import does not change live terminals/workspaces, so the orphan-cleanup
    // effect will not run. Reuse the last known live target set (empty is
    // valid: nothing live) to mark chats bound to missing scopes as dangling
    // so /chats can offer /rebind.
    cleanupOrphanedAISessions(latestAIActiveTargetIdsSnapshot);
    const nextSessions =
      latestAISessionsSnapshot
      ?? next;
    sessionsRef.current = nextSessions;
    setSessionsRaw(nextSessions);
    setActiveSessionIdMapRaw(
      latestAIActiveSessionMapSnapshot
        ?? localStorageAdapter.read<Record<string, string | null>>(STORAGE_KEY_AI_ACTIVE_SESSION_MAP)
        ?? {},
    );
    for (const session of nextSessions) {
      const change = plan.changes.get(session.id);
      if (change) {
        counts[change]++;
        counts.skipped--;
      }
    }
    await cleanup;
    return counts;
  }, []);

  const updateSessionExternalSessionId = useCallback((sessionId: string, externalSessionId: string | undefined) => {
    mutateSessions(prev => {
      const next = prev.map(s => (
        s.id === sessionId && s.externalSessionId !== externalSessionId
          ? { ...s, externalSessionId }
          : s
      ));
      debouncedPersistSessions();
      return next;
    });
  }, [mutateSessions, debouncedPersistSessions]);

  // Local-only retention. Synced history must match the full-history storage
  // policy. The in-memory bound follows the user-configurable per-session cap
  // (see aiStateSnapshots.readAiSessionMessageCap) but never below this floor,
  // so the default behavior is unchanged and RAM stays bounded when the user
  // lowers the persisted cap.
  const MIN_IN_MEMORY_MESSAGES_PER_SESSION = 500;

  const addMessageToSession = useCallback((sessionId: string, message: ChatMessage) => {
    const syncEnabled = localStorageAdapter.read<{ enabled?: boolean }>(STORAGE_KEY_CLOUD_SYNC_AI_SESSIONS)?.enabled === true;
    const inMemoryCap = Math.max(readAiSessionMessageCap(), MIN_IN_MEMORY_MESSAGES_PER_SESSION);
    mutateSessions(prev => {
      const next = prev.map(s => {
        if (s.id !== sessionId) return s;
        let msgs = [...s.messages, message];
        // Dropping synced prefixes makes the next cloud merge add them back.
        if (!syncEnabled && msgs.length > inMemoryCap) {
          const systemMsgs = msgs.filter(m => m.role === 'system');
          const nonSystemMsgs = msgs.filter(m => m.role !== 'system');
          const dropped = nonSystemMsgs.length - (inMemoryCap - systemMsgs.length);
          console.warn(`[useAIState] Session ${sessionId}: trimmed ${dropped} oldest non-system message(s) to stay within ${inMemoryCap} limit`);
          msgs = [...systemMsgs, ...nonSystemMsgs.slice(-inMemoryCap + systemMsgs.length)];
        }
        return { ...s, messages: msgs, updatedAt: Date.now() };
      });
      debouncedPersistSessions();
      return next;
    });
  }, [mutateSessions, debouncedPersistSessions]);

  const updateLastMessage = useCallback((sessionId: string, updater: (msg: ChatMessage) => ChatMessage) => {
    mutateSessions(prev => {
      const next = prev.map(s => {
        if (s.id !== sessionId || s.messages.length === 0) return s;
        const msgs = [...s.messages];
        const previous = msgs[msgs.length - 1];
        const updated = updater(previous);
        if (updated === previous) return s;
        const now = Date.now();
        msgs[msgs.length - 1] = { ...updated, updatedAt: Math.max(now, (previous.updatedAt ?? 0) + 1) };
        return { ...s, messages: msgs, updatedAt: now };
      });
      debouncedPersistSessions();
      return next;
    });
  }, [mutateSessions, debouncedPersistSessions]);

  const updateMessageById = useCallback((sessionId: string, messageId: string, updater: (msg: ChatMessage) => ChatMessage) => {
    mutateSessions(prev => {
      const next = prev.map(s => {
        if (s.id !== sessionId) return s;
        const idx = s.messages.findIndex(m => m.id === messageId);
        if (idx === -1) return s;
        const msgs = [...s.messages];
        const previous = msgs[idx];
        const updated = updater(previous);
        if (updated === previous) return s;
        const now = Date.now();
        msgs[idx] = { ...updated, updatedAt: Math.max(now, (previous.updatedAt ?? 0) + 1) };
        return { ...s, messages: msgs, updatedAt: now };
      });
      debouncedPersistSessions();
      return next;
    });
  }, [mutateSessions, debouncedPersistSessions]);

  const persistContextCompaction = useCallback((
    sessionId: string,
    contextCompaction: AISessionContextCompaction,
  ) => {
    mutateSessions(prev => {
      const next = prev.map(s => s.id === sessionId
        ? { ...s, contextCompaction, updatedAt: Date.now() }
        : s);
      persistSessions(next);
      return next;
    });
  }, [mutateSessions, persistSessions]);

  const ensureDraftForScope = useCallback((scopeKey: string, agentId: string): void => {
    const prev = latestAIDraftsByScopeSnapshot;
    const next = ensureDraftForScopeState(prev, scopeKey, agentId);
    if (next === prev) return;
    const textOnly = draftsByScopeEqualIgnoringAllComposerText(prev, next);
    setLatestAIDraftsByScopeSnapshot(next);
    setDraftsByScopeRaw(next);
    if (textOnly) return;
    bumpDraftMutationVersion(scopeKey);
    emitAIStateChanged(AI_STATE_CHANGED_DRAFTS_BY_SCOPE);
  }, []);

  const updateDraft = useCallback((
    scopeKey: string,
    fallbackAgentId: string,
    updater: (draft: AIDraft) => AIDraft,
  ): void => {
    const prev = latestAIDraftsByScopeSnapshot;
    const next = updateDraftForScope(
      prev,
      scopeKey,
      fallbackAgentId,
      (draft) => {
        const updated = updater(draft);
        if (updated === draft) return draft;
        return {
          ...updated,
          updatedAt: Date.now(),
        };
      },
    );
    if (next === prev) return;
    const textOnly = draftsByScopeEqualIgnoringAllComposerText(prev, next);
    setLatestAIDraftsByScopeSnapshot(next);
    setDraftsByScopeRaw(next);
    if (textOnly) return;
    bumpDraftMutationVersion(scopeKey);
    emitAIStateChanged(AI_STATE_CHANGED_DRAFTS_BY_SCOPE);
  }, []);

  const updateDraftIfPresent = useCallback((
    scopeKey: string,
    updater: (draft: AIDraft) => AIDraft,
  ): void => {
    const prev = latestAIDraftsByScopeSnapshot;
    const currentDraft = prev[scopeKey];
    if (!currentDraft) return;

    const updated = updater(currentDraft);
    const nextDraft = updated === currentDraft
      ? currentDraft
      : {
        ...updated,
        updatedAt: Date.now(),
      };
    if (nextDraft === currentDraft) return;
    const next: DraftsByScope = {
      ...prev,
      [scopeKey]: nextDraft,
    };
    const textOnly = draftsByScopeEqualIgnoringAllComposerText(prev, next);
    setLatestAIDraftsByScopeSnapshot(next);
    setDraftsByScopeRaw(next);
    if (textOnly) return;
    bumpDraftMutationVersion(scopeKey);
    emitAIStateChanged(AI_STATE_CHANGED_DRAFTS_BY_SCOPE);
  }, []);

  const showDraftView = useCallback((scopeKey: string) => {
    const currentActiveSessionIdMap = latestAIActiveSessionMapSnapshot
      ?? localStorageAdapter.read<Record<string, string | null>>(STORAGE_KEY_AI_ACTIVE_SESSION_MAP)
      ?? {};
    const next = activateDraftView(
      currentActiveSessionIdMap,
      panelViewByScope,
      scopeKey,
    );

    if (next.activeSessionIdMap !== currentActiveSessionIdMap) {
      setLatestAIActiveSessionMapSnapshot(next.activeSessionIdMap);
      localStorageAdapter.write(STORAGE_KEY_AI_ACTIVE_SESSION_MAP, next.activeSessionIdMap);
      setActiveSessionIdMapRaw(next.activeSessionIdMap);
      emitAIStateChanged(STORAGE_KEY_AI_ACTIVE_SESSION_MAP);
    }

    if (next.panelViewByScope !== panelViewByScope) {
      setLatestAIPanelViewByScopeSnapshot(next.panelViewByScope);
      setPanelViewByScopeRaw(next.panelViewByScope);
      emitAIStateChanged(AI_STATE_CHANGED_PANEL_VIEW_BY_SCOPE);
    }
  }, [panelViewByScope]);

  const showSessionView = useCallback((scopeKey: string, sessionId: string) => {
    setPanelViewByScope((prev) => setSessionView(prev, scopeKey, sessionId));
  }, [setPanelViewByScope]);

  const clearDraftForScope = useCallback((scopeKey: string) => {
    const prevDraftsByScope = latestAIDraftsByScopeSnapshot;
    const currentPanelViewByScope = latestAIPanelViewByScopeSnapshot ?? panelViewByScope;
    const next = clearScopeDraftState(
      prevDraftsByScope,
      currentPanelViewByScope,
      scopeKey,
    );
    const draftsChanged = next.draftsByScope !== prevDraftsByScope;
    const panelViewChanged = next.panelViewByScope !== currentPanelViewByScope;

    if (!draftsChanged && !panelViewChanged) return;

    bumpDraftMutationVersion(scopeKey);
    bumpDraftUploadGeneration(scopeKey);

    if (draftsChanged) {
      setLatestAIDraftsByScopeSnapshot(next.draftsByScope);
      setDraftsByScopeRaw(next.draftsByScope);
      emitAIStateChanged(AI_STATE_CHANGED_DRAFTS_BY_SCOPE);
    }

    if (panelViewChanged) {
      setLatestAIPanelViewByScopeSnapshot(next.panelViewByScope);
      setPanelViewByScopeRaw(next.panelViewByScope);
      emitAIStateChanged(AI_STATE_CHANGED_PANEL_VIEW_BY_SCOPE);
    }
  }, [panelViewByScope]);

  const addDraftFiles = useCallback(async (
    scopeKey: string,
    fallbackAgentId: string,
    inputFiles: File[],
  ): Promise<ConvertFilesResult> => {
    ensureDraftForScope(scopeKey, fallbackAgentId);
    const initialUploadGeneration = getDraftUploadGeneration(scopeKey);
    const result = await convertFilesToUploads(inputFiles);
    if (result.uploads.length === 0) return result;

    if (getDraftUploadGeneration(scopeKey) !== initialUploadGeneration) {
      return result;
    }

    updateDraftIfPresent(scopeKey, (draft) => ({
      ...draft,
      attachments: [...draft.attachments, ...result.uploads],
    }));
    return result;
  }, [ensureDraftForScope, updateDraftIfPresent]);

  const removeDraftFile = useCallback((scopeKey: string, fallbackAgentId: string, fileId: string) => {
    updateDraft(scopeKey, fallbackAgentId, (draft) => ({
      ...draft,
      attachments: draft.attachments.filter((file) => file.id !== fileId),
    }));
  }, [updateDraft]);

  const cleanupOrphanedSessions = useCallback((activeTargetIds: Set<string>) => {
    cleanupOrphanedAISessions(activeTargetIds);
    if (!isAiSessionsHydrationComplete()) return;

    const nextSessions =
      latestAISessionsSnapshot
      ?? getPersistedAiSessionsSnapshot();
    sessionsRef.current = nextSessions;
    setSessionsRaw(nextSessions);
    setActiveSessionIdMapRaw(
      latestAIActiveSessionMapSnapshot
        ?? localStorageAdapter.read<Record<string, string | null>>(STORAGE_KEY_AI_ACTIVE_SESSION_MAP)
        ?? {},
    );
    setDraftsByScopeRaw(latestAIDraftsByScopeSnapshot ?? {});
    setPanelViewByScopeRaw(latestAIPanelViewByScopeSnapshot ?? {});
  }, []);

  const seedWorkspaceActiveSessionFromMembers = useCallback((input: {
    workspaceId: string;
    memberTerminalIds: readonly string[];
    preferredTerminalId?: string | null;
  }) => {
    const currentMap =
      latestAIActiveSessionMapSnapshot
      ?? localStorageAdapter.read<Record<string, string | null>>(STORAGE_KEY_AI_ACTIVE_SESSION_MAP)
      ?? {};
    const currentPanelViewByScope = latestAIPanelViewByScopeSnapshot ?? {};
    const seeded = seedWorkspaceAIActiveSessionFromMembers({
      activeSessionIdMap: currentMap,
      panelViewByScope: currentPanelViewByScope,
      workspaceId: input.workspaceId,
      memberTerminalIds: input.memberTerminalIds,
      preferredTerminalId: input.preferredTerminalId,
    });
    if (!seeded) return;
    setLatestAIActiveSessionMapSnapshot(seeded.activeSessionIdMap);
    localStorageAdapter.write(STORAGE_KEY_AI_ACTIVE_SESSION_MAP, seeded.activeSessionIdMap);
    emitAIStateChanged(STORAGE_KEY_AI_ACTIVE_SESSION_MAP);
    setActiveSessionIdMapRaw(seeded.activeSessionIdMap);
    if (seeded.panelViewChanged) {
      setLatestAIPanelViewByScopeSnapshot(seeded.panelViewByScope);
      emitAIStateChanged(AI_STATE_CHANGED_PANEL_VIEW_BY_SCOPE);
      setPanelViewByScopeRaw(seeded.panelViewByScope);
    }
  }, []);

  const handoffDissolvedWorkspaceScope = useCallback((input: {
    workspaceId: string;
    terminalIds: readonly string[];
    preferredTerminalId?: string | null;
  }) => {
    const currentMap =
      latestAIActiveSessionMapSnapshot
      ?? localStorageAdapter.read<Record<string, string | null>>(STORAGE_KEY_AI_ACTIVE_SESSION_MAP)
      ?? {};
    const currentSessions =
      latestAISessionsSnapshot
      ?? getPersistedAiSessionsSnapshot();
    const currentPanelViewByScope = latestAIPanelViewByScopeSnapshot ?? {};
    const result = handoffDissolvedWorkspaceAIScope({
      activeSessionIdMap: currentMap,
      sessions: currentSessions,
      workspaceId: input.workspaceId,
      terminalIds: input.terminalIds,
      preferredTerminalId: input.preferredTerminalId,
      panelViewByScope: currentPanelViewByScope,
    });
    if (!result.changed) {
      // 工作区解散时，即使会话本身保持原 binding（result.changed 为 false），也要将钉在该工作区上的队列交接给存活成员
      retargetDissolvedWorkspaceQueuedMessages(input.workspaceId, result.sessions, {
        survivingTerminalIds: input.terminalIds,
        preferredTerminalId: input.preferredTerminalId,
      });
      return;
    }

    if (result.activeSessionIdMap !== currentMap) {
      setLatestAIActiveSessionMapSnapshot(result.activeSessionIdMap);
      localStorageAdapter.write(STORAGE_KEY_AI_ACTIVE_SESSION_MAP, result.activeSessionIdMap);
      emitAIStateChanged(STORAGE_KEY_AI_ACTIVE_SESSION_MAP);
      setActiveSessionIdMapRaw(result.activeSessionIdMap);
    }

    if (result.sessions !== currentSessions) {
      sessionsRef.current = result.sessions;
      setLatestAISessionsSnapshot(result.sessions);
      persistSessions(result.sessions);
      setSessionsRaw(result.sessions);
    }

    // 先更新 latestAISessionsSnapshot，再同步转移钉在该工作区上的队列与预检条目，保证订阅者读取到最新会话作用域
    retargetDissolvedWorkspaceQueuedMessages(input.workspaceId, result.sessions, {
      survivingTerminalIds: input.terminalIds,
      preferredTerminalId: input.preferredTerminalId,
    });

    if (result.panelViewByScope !== currentPanelViewByScope) {
      setLatestAIPanelViewByScopeSnapshot(result.panelViewByScope);
      emitAIStateChanged(AI_STATE_CHANGED_PANEL_VIEW_BY_SCOPE);
      setPanelViewByScopeRaw(result.panelViewByScope);
    }
  }, [persistSessions]);

  const retargetWorkspaceActiveChatForMemberLoss = useCallback((input: {
    workspaceId: string;
    previousMemberTerminalIds: readonly string[];
    currentMemberTerminalIds: readonly string[];
    preferredTerminalId?: string | null;
    activeTargetIds?: ReadonlySet<string>;
  }) => {
    const currentMap =
      latestAIActiveSessionMapSnapshot
      ?? localStorageAdapter.read<Record<string, string | null>>(STORAGE_KEY_AI_ACTIVE_SESSION_MAP)
      ?? {};
    const currentSessions =
      latestAISessionsSnapshot
      ?? getPersistedAiSessionsSnapshot();
    const result = retargetWorkspaceActiveChatAfterMemberLoss({
      activeSessionIdMap: currentMap,
      sessions: currentSessions,
      workspaceId: input.workspaceId,
      previousMemberTerminalIds: input.previousMemberTerminalIds,
      currentMemberTerminalIds: input.currentMemberTerminalIds,
      preferredTerminalId: input.preferredTerminalId,
      activeTargetIds: input.activeTargetIds,
    });
    if (!result.changed) return;

    if (result.activeSessionIdMap !== currentMap) {
      setLatestAIActiveSessionMapSnapshot(result.activeSessionIdMap);
      localStorageAdapter.write(STORAGE_KEY_AI_ACTIVE_SESSION_MAP, result.activeSessionIdMap);
      emitAIStateChanged(STORAGE_KEY_AI_ACTIVE_SESSION_MAP);
      setActiveSessionIdMapRaw(result.activeSessionIdMap);
    }

    if (result.sessions !== currentSessions) {
      sessionsRef.current = result.sessions;
      setLatestAISessionsSnapshot(result.sessions);
      persistSessions(result.sessions);
      setSessionsRaw(result.sessions);
      // 存活工作区丢失成员终端时，保留工作区对已重绑活跃聊天的队列归属，避免被误判为显式 /rebind
      retargetWorkspaceMemberLossQueuedMessages(input.workspaceId, currentSessions, result.sessions);
    }
  }, [persistSessions]);

  // Stream/message updates publish here so AIConfig Context consumers do not
  // re-render on every token. AIChatPanelsHost reads aiSessionsStore instead.
  useLayoutEffect(() => {
    publishAISessionsSnapshot({
      sessions,
      activeSessionIdMap,
      draftsByScope,
      panelViewByScope,
    });
  }, [sessions, activeSessionIdMap, draftsByScope, panelViewByScope]);

  return useMemo(() => ({
    providers,
    setProviders,
    addProvider,
    updateProvider,
    removeProvider,
    activeProviderId,
    setActiveProviderId,
    activeModelId,
    setActiveModelId,
    activeProvider,
    globalPermissionMode,
    setGlobalPermissionMode,
    toolIntegrationMode,
    setToolIntegrationMode,
    hostPermissions,
    setHostPermissions,
    externalAgents,
    setExternalAgents,
    defaultAgentId,
    setDefaultAgentId,
    commandBlocklist,
    setCommandBlocklist,
    commandTimeout,
    setCommandTimeout,
    responseIdleTimeout,
    setResponseIdleTimeout,
    maxIterations,
    setMaxIterations,
    toolOutputMaxChars,
    setToolOutputMaxChars,
    agentModelMap,
    setAgentModel,
    agentProviderMap,
    setAgentProvider,
    agentThinkingMap,
    setAgentThinking,
    agentMidTurnDeliveryMap,
    setAgentMidTurnDeliveryMode,
    webSearchConfig,
    setWebSearchConfig,
    quickMessages,
    setQuickMessages,
    autoLlmTitle,
    setAutoLlmTitle,
    titleModel,
    setTitleModel,
    // sessions / activeSessionIdMap / draftsByScope / panelViewByScope live in
    // aiSessionsStore so streaming updates do not rebuild this config object.
    setActiveSessionId,
    ensureDraftForScope,
    updateDraft,
    showDraftView,
    showSessionView,
    clearDraftForScope,
    addDraftFiles,
    removeDraftFile,
    createSession,
    undoLastTurnInSession,
    deleteSession,
    deleteSessionsByTarget,
    updateSessionTitle,
    autoTitleSession,
    regenerateSessionTitle,
    rebindSessionScope,
    exportSessionsBackup,
    importSessionsBackup,
    updateSessionExternalSessionId,
    addMessageToSession,
    updateLastMessage,
    updateMessageById,
    persistContextCompaction,
    cleanupOrphanedSessions,
    seedWorkspaceActiveSessionFromMembers,
    handoffDissolvedWorkspaceScope,
    retargetWorkspaceActiveChatForMemberLoss,
    forkSessionFromMessage,
  }), [
    providers,
    setProviders,
    addProvider,
    updateProvider,
    removeProvider,
    activeProviderId,
    setActiveProviderId,
    activeModelId,
    setActiveModelId,
    activeProvider,
    globalPermissionMode,
    setGlobalPermissionMode,
    toolIntegrationMode,
    setToolIntegrationMode,
    hostPermissions,
    setHostPermissions,
    externalAgents,
    setExternalAgents,
    defaultAgentId,
    setDefaultAgentId,
    commandBlocklist,
    setCommandBlocklist,
    commandTimeout,
    setCommandTimeout,
    responseIdleTimeout,
    setResponseIdleTimeout,
    maxIterations,
    setMaxIterations,
    toolOutputMaxChars,
    setToolOutputMaxChars,
    agentModelMap,
    setAgentModel,
    agentProviderMap,
    setAgentProvider,
    agentThinkingMap,
    setAgentThinking,
    agentMidTurnDeliveryMap,
    setAgentMidTurnDeliveryMode,
    webSearchConfig,
    setWebSearchConfig,
    quickMessages,
    setQuickMessages,
    autoLlmTitle,
    setAutoLlmTitle,
    titleModel,
    setTitleModel,
    setActiveSessionId,
    ensureDraftForScope,
    updateDraft,
    showDraftView,
    showSessionView,
    clearDraftForScope,
    addDraftFiles,
    removeDraftFile,
    createSession,
    undoLastTurnInSession,
    deleteSession,
    deleteSessionsByTarget,
    updateSessionTitle,
    autoTitleSession,
    regenerateSessionTitle,
    rebindSessionScope,
    exportSessionsBackup,
    importSessionsBackup,
    updateSessionExternalSessionId,
    addMessageToSession,
    updateLastMessage,
    updateMessageById,
    persistContextCompaction,
    cleanupOrphanedSessions,
    seedWorkspaceActiveSessionFromMembers,
    handoffDissolvedWorkspaceScope,
    retargetWorkspaceActiveChatForMemberLoss,
    forkSessionFromMessage,
  ]);
}
