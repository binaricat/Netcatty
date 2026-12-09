/**
 * Pure crash-breadcrumb and quarantine state transitions for IndexedDB AI
 * session reads (issue #4765).
 *
 * When a legacy IndexedDB record exceeds Chromium's IPC / V8 memory limits,
 * calling `store.get(id)` can terminate the renderer process before any JS
 * `catch` block runs. Persisting `pendingReadId` synchronously before each
 * `store.get(id)` lets the next launch detect the incomplete read and
 * quarantine that key so healthy sessions and the rest of the app load cleanly.
 */

export interface AiSessionsIdbRecoveryState {
  pendingReadId: string | null;
  quarantinedIds: string[];
}

export const EMPTY_AI_SESSIONS_IDB_RECOVERY_STATE: AiSessionsIdbRecoveryState = Object.freeze({
  pendingReadId: null,
  quarantinedIds: [],
});

function isNonEmptyString(value: unknown): value is string {
  return typeof value === 'string' && value.length > 0;
}

export function normalizeAiSessionsIdbRecoveryState(raw: unknown): AiSessionsIdbRecoveryState {
  if (!raw || typeof raw !== 'object') {
    return { pendingReadId: null, quarantinedIds: [] };
  }
  const source = raw as { pendingReadId?: unknown; quarantinedIds?: unknown };
  const pendingReadId = isNonEmptyString(source.pendingReadId) ? source.pendingReadId : null;
  const quarantinedIds: string[] = [];
  if (Array.isArray(source.quarantinedIds)) {
    const seen = new Set<string>();
    for (const item of source.quarantinedIds) {
      if (!isNonEmptyString(item) || seen.has(item)) continue;
      seen.add(item);
      quarantinedIds.push(item);
    }
  }
  return { pendingReadId, quarantinedIds };
}

export function isRecoveryStateEmpty(state: AiSessionsIdbRecoveryState): boolean {
  return state.pendingReadId === null && state.quarantinedIds.length === 0;
}

/**
 * If a previous read left `pendingReadId` behind (renderer crashed mid-get),
 * promote it to `quarantinedIds` and clear `pendingReadId`.
 */
export function promotePendingReadToQuarantine(
  state: AiSessionsIdbRecoveryState,
): { state: AiSessionsIdbRecoveryState; promotedId: string | null } {
  if (!state.pendingReadId) {
    return { state, promotedId: null };
  }
  const promotedId = state.pendingReadId;
  const quarantinedIds = state.quarantinedIds.includes(promotedId)
    ? state.quarantinedIds
    : [...state.quarantinedIds, promotedId];
  return {
    state: {
      pendingReadId: null,
      quarantinedIds,
    },
    promotedId,
  };
}

export function beginPendingSessionRead(
  state: AiSessionsIdbRecoveryState,
  id: string,
): AiSessionsIdbRecoveryState {
  if (state.pendingReadId === id) return state;
  return {
    pendingReadId: id,
    quarantinedIds: state.quarantinedIds,
  };
}

export function clearPendingSessionRead(
  state: AiSessionsIdbRecoveryState,
  id?: string,
): AiSessionsIdbRecoveryState {
  if (state.pendingReadId === null) return state;
  if (id !== undefined && state.pendingReadId !== id) return state;
  return {
    pendingReadId: null,
    quarantinedIds: state.quarantinedIds,
  };
}

export function quarantineSessionId(
  state: AiSessionsIdbRecoveryState,
  id: string,
): AiSessionsIdbRecoveryState {
  const alreadyQuarantined = state.quarantinedIds.includes(id);
  const clearsPending = state.pendingReadId === id;
  if (alreadyQuarantined && !clearsPending) return state;
  return {
    pendingReadId: clearsPending ? null : state.pendingReadId,
    quarantinedIds: alreadyQuarantined ? state.quarantinedIds : [...state.quarantinedIds, id],
  };
}

export function removeQuarantinedSessionIds(
  state: AiSessionsIdbRecoveryState,
  ids: readonly string[],
): AiSessionsIdbRecoveryState {
  if (ids.length === 0) return state;
  const removeSet = new Set(ids);
  const nextQuarantined = state.quarantinedIds.filter((id) => !removeSet.has(id));
  const nextPending = state.pendingReadId && removeSet.has(state.pendingReadId)
    ? null
    : state.pendingReadId;
  if (nextQuarantined.length === state.quarantinedIds.length && nextPending === state.pendingReadId) {
    return state;
  }
  return {
    pendingReadId: nextPending,
    quarantinedIds: nextQuarantined,
  };
}

export function pruneQuarantinedSessionIds(
  state: AiSessionsIdbRecoveryState,
  existingIds: ReadonlySet<string>,
): AiSessionsIdbRecoveryState {
  if (state.quarantinedIds.length === 0) return state;
  const nextQuarantined = state.quarantinedIds.filter((id) => existingIds.has(id));
  if (nextQuarantined.length === state.quarantinedIds.length) return state;
  return {
    pendingReadId: state.pendingReadId,
    quarantinedIds: nextQuarantined,
  };
}
