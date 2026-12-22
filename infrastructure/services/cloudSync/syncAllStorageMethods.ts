/* eslint-disable @typescript-eslint/no-explicit-any */
import {
  SYNC_CONSTANTS,
  SYNC_STORAGE_KEYS,
  isProviderReadyForSync,
} from '../../../domain/sync';
import { version as appVersion } from '../../../package.json';
import { EncryptionService } from '../EncryptionService';
import { decryptProviderSecrets } from '../../persistence/secureFieldAdapter';
import { mergeAiSessionLists, mergeSyncPayloads } from '../../../domain/syncMerge';
import { syncBaseWriteTag, originalBaseTag, withBaseIdentity } from './syncBaseIdentity';
import { cloudSyncPayloadsEqual } from '../../../domain/convergentSync';
import { stripSyncPayloadEncryptedCredentials, healPoisonedSecretsForMerge } from '../../../domain/credentials';
import {
  SYNC_SNAPSHOT_LIMIT,
  summarizeSyncChanges,
  withSyncReliabilityMeta,
} from '../../../domain/syncReliability';
import { detectSuspiciousShrink, type ShrinkFinding } from '../../../domain/syncGuards';
import { isPreserveDeletionsStrategy, resolveCloudSyncConflictAction, type CloudSyncConflictAction, type CloudSyncStrategy } from '../../../domain/syncStrategy';
import { assertConvergentSyncWriteCompatible } from '../../../domain/convergentSync';
import { createSyncCancelledError, isSyncCancelledError } from '../adapters/adapterAbort';
import { getConvergentSyncLocalConfig } from '../convergentSyncConfig';
import { syncAllProvidersConvergentlyImpl } from './convergentSyncRuntimeMethods';
import {
  coalesceStoredSyncPreferences,
  hasSyncPreferenceFields,
  resolveSyncPreferencesForPersist,
  resolveSyncVersionsForPersist,
} from './syncConfigPersist';
import type { CloudAdapter } from '../adapters';
import type {
  CloudProvider,
  ProviderConnection,
  SyncedFile,
  SyncHistoryEntry,
  SyncSnapshotEntry,
  SyncPayload,
  SyncResult,
} from '../../../domain/sync';
// CloudProvider used when clearing dynamic plugin-provider bases/anchors.
import {
  decryptLocalStorageValue,
  encryptLocalStorageValue,
} from './encryptedLocalStorage';
import {
  commitSyncBaseline,
  type SyncBlobReplacement,
  deleteSyncBlobIfExpected,
  deleteSyncBlobsFromIdb,
  idbDeleteSyncBlobs,
  idbGetSyncBlob,
  idbPutSyncBlob,
  idbPutSyncBlobIfAbsent,
  isSyncBlobIdbAvailable,
} from './syncBlobIdbStorage';
import { convergentProviderBaselineIdentityKey, pruneUnreferencedConvergentBaselineContents } from './convergentSyncStorageMethods';

function getSyncSecurityGeneration(manager: any): number | undefined {
  return typeof manager.getSyncSecurityGeneration === 'function'
    ? manager.getSyncSecurityGeneration()
    : undefined;
}

function assertSyncSecurityGeneration(manager: any, generation?: number): void {
  if (typeof manager.assertSyncSecurityGeneration === 'function') {
    manager.assertSyncSecurityGeneration(generation);
  }
}

function remoteCoversSyncDeletions(outgoing: SyncPayload, remote: SyncPayload): boolean {
  const remoteDeletions = new Set(
    (remote.syncMeta?.deletions ?? []).map(({ entityType, id }) => JSON.stringify([entityType, id])),
  );
  return (outgoing.syncMeta?.deletions ?? []).every(({ entityType, id }) =>
    remoteDeletions.has(JSON.stringify([entityType, id])),
  );
}

async function downloadRemoteForSyncAllImpl(this: any,
  provider: CloudProvider,
  remoteFile: SyncedFile,
  syncSecurityGeneration?: number,
  syncSignal?: AbortSignal,
): Promise<SyncResult> {
  assertSyncSecurityGeneration(this, syncSecurityGeneration);
  if (syncSignal?.aborted) {
    throw syncSignal.reason ?? createSyncCancelledError();
  }
  const payload = stripSyncPayloadEncryptedCredentials(
    await EncryptionService.decryptPayload(remoteFile, this.masterPassword),
  );
  assertSyncSecurityGeneration(this, syncSecurityGeneration);
  if (syncSignal?.aborted) {
    throw syncSignal.reason ?? createSyncCancelledError();
  }
  this.updateProviderStatus(provider, 'connected');

  const result: SyncResult = {
    success: true,
    provider,
    action: 'download',
    version: remoteFile.meta.version,
    mergedPayload: payload,
    remoteFile,
  };
  this.emit({ type: 'SYNC_COMPLETED', provider, result });
  return result;
}

const SYNC_HISTORY_STORAGE_KEY = 'netcatty_sync_history_v1';
const SYNC_SNAPSHOTS_STORAGE_KEY = 'netcatty_sync_snapshots_v1';
const PENDING_CANCEL_ROLLBACK_KEY_PREFIX = 'netcatty.sync.pendingCancelRollback.';

interface PendingCancellationRollback {
  prevBase: SyncPayload | null;
  writtenBase: SyncPayload;
  writtenWriteTag?: string;
  initialConnection: ProviderConnection | undefined;
  resourceId: string | undefined;
  anchorCleanupPending?: boolean;
}

const writtenSyncBaseTags = new WeakMap<SyncPayload, Map<string, string>>();
const readSyncBaseRawRecords = new WeakMap<
  SyncPayload,
  Map<string, { encoded: string; key: CryptoKey }>
>();
const replacedSyncBasePredecessors = new WeakMap<
  SyncPayload,
  Map<string, { encoded: string | null; payload: SyncPayload | null; key: CryptoKey }>
>();

function recordReplacedSyncBasePredecessor(
  writtenPayload: SyncPayload,
  provider: CloudProvider | undefined,
  predecessor: { encoded: string | null; payload: SyncPayload | null; key: CryptoKey },
): void {
  let byProvider = replacedSyncBasePredecessors.get(writtenPayload);
  if (!byProvider) {
    byProvider = new Map();
    replacedSyncBasePredecessors.set(writtenPayload, byProvider);
  }
  byProvider.set(provider ?? '', predecessor);
}

function getReplacedSyncBasePredecessor(
  writtenPayload: SyncPayload,
  provider: CloudProvider | undefined,
): { encoded: string | null; payload: SyncPayload | null; key: CryptoKey } | undefined {
  return replacedSyncBasePredecessors.get(writtenPayload)?.get(provider ?? '');
}

function recordReadSyncBaseRaw(
  payload: SyncPayload,
  provider: CloudProvider | undefined,
  encoded: string,
  key: CryptoKey,
): void {
  let byProvider = readSyncBaseRawRecords.get(payload);
  if (!byProvider) {
    byProvider = new Map<string, { encoded: string; key: CryptoKey }>();
    readSyncBaseRawRecords.set(payload, byProvider);
  }
  byProvider.set(provider ?? '', { encoded, key });
}

function getReadSyncBaseRaw(
  payload: SyncPayload,
  provider: CloudProvider | undefined,
  key: CryptoKey,
): string | undefined {
  const entry = readSyncBaseRawRecords.get(payload)?.get(provider ?? '');
  if (!entry || entry.key !== key) return undefined;
  return entry.encoded;
}

async function decodeLocalBase(encoded: string, key: CryptoKey, provider?: CloudProvider): Promise<SyncPayload> {
  const payload = await decryptLocalStorageValue<SyncPayload>(encoded, key);
  recordWrittenSyncBaseTag(payload, provider, encoded);
  return payload;
}

function recordWrittenSyncBaseTag(
  payload: SyncPayload,
  provider: CloudProvider | undefined,
  encoded: string,
  fresh = false,
): void {
  const tag = fresh ? syncBaseWriteTag(encoded) : originalBaseTag(payload, encoded);
  if (!tag) return;
  let byProvider = writtenSyncBaseTags.get(payload);
  if (!byProvider) {
    byProvider = new Map<string, string>();
    writtenSyncBaseTags.set(payload, byProvider);
  }
  byProvider.set(provider ?? '', tag);
}

function getWrittenSyncBaseTag(
  payload: SyncPayload,
  provider: CloudProvider | undefined,
): string | undefined {
  return writtenSyncBaseTags.get(payload)?.get(provider ?? '');
}

function pendingRollbackStorageKey(provider: CloudProvider): string {
  return `${PENDING_CANCEL_ROLLBACK_KEY_PREFIX}${provider}`;
}

function getPendingRollbackMap(manager: any): Map<CloudProvider, PendingCancellationRollback> {
  if (!(manager.pendingCancellationRollbacks instanceof Map)) {
    manager.pendingCancellationRollbacks = new Map<CloudProvider, PendingCancellationRollback>();
  }
  return manager.pendingCancellationRollbacks;
}

const MAX_PENDING_ROLLBACK_MARKERS = 8;

interface PersistedPendingRollbackMarker {
  writtenSyncedAt: number;
  writtenWriteTag?: string;
  hasPrevBase?: boolean;
  prevSyncedAt?: number | null;
  prevWriteTag?: string;
  anchorCleanupPending?: boolean;
  cleanupLegacyWriteTag?: string;
}

function pendingRollbackMarkerKey(
  marker: { writtenSyncedAt: number; writtenWriteTag?: string },
): string {
  return marker.writtenWriteTag
    ? `${marker.writtenSyncedAt}:${marker.writtenWriteTag}`
    : String(marker.writtenSyncedAt);
}

function parsePendingRollbackMarkers(raw: unknown): PersistedPendingRollbackMarker[] {
  let value = raw;
  if (typeof value === 'string') {
    try {
      value = JSON.parse(value);
    } catch {
      return [];
    }
  }
  if (!value || typeof value !== 'object') return [];
  const record = value as {
    writtenSyncedAt?: unknown;
    writtenWriteTag?: unknown;
    hasPrevBase?: unknown;
    prevSyncedAt?: unknown;
    anchorCleanupPending?: unknown;
    markers?: unknown;
  };
  const candidates = Array.isArray(record.markers) ? record.markers : [record];
  const byKey = new Map<string, PersistedPendingRollbackMarker>();
  for (const item of candidates) {
    if (!item || typeof item !== 'object') continue;
    const entry = item as {
      writtenSyncedAt?: unknown;
      writtenWriteTag?: unknown;
      hasPrevBase?: unknown;
      prevSyncedAt?: unknown;
      prevWriteTag?: unknown;
      anchorCleanupPending?: unknown;
      cleanupLegacyWriteTag?: unknown;
    };
    if (typeof entry.writtenSyncedAt !== 'number') continue;
    const parsed: PersistedPendingRollbackMarker = {
      writtenSyncedAt: entry.writtenSyncedAt,
      ...(typeof entry.writtenWriteTag === 'string' && entry.writtenWriteTag.length > 0
        ? { writtenWriteTag: entry.writtenWriteTag }
        : {}),
      hasPrevBase: typeof entry.hasPrevBase === 'boolean' ? entry.hasPrevBase : undefined,
      prevSyncedAt: typeof entry.prevSyncedAt === 'number' || entry.prevSyncedAt === null ? entry.prevSyncedAt : undefined,
      ...(typeof entry.prevWriteTag === 'string' && entry.prevWriteTag.length > 0
        ? { prevWriteTag: entry.prevWriteTag }
        : {}),
      ...(entry.anchorCleanupPending === true ? { anchorCleanupPending: true } : {}),
      ...(typeof entry.cleanupLegacyWriteTag === 'string' ? { cleanupLegacyWriteTag: entry.cleanupLegacyWriteTag } : {}),
    };
    byKey.set(pendingRollbackMarkerKey(parsed), parsed);
  }
  return Array.from(byKey.values());
}

function mergePendingRollbackMarker(
  existing: readonly PersistedPendingRollbackMarker[],
  incoming: PersistedPendingRollbackMarker,
): PersistedPendingRollbackMarker[] {
  const incomingKey = pendingRollbackMarkerKey(incoming);
  const prior = existing.find((m) => pendingRollbackMarkerKey(m) === incomingKey);
  const nextEntry: PersistedPendingRollbackMarker = {
    ...incoming,
    ...(prior?.cleanupLegacyWriteTag && !incoming.cleanupLegacyWriteTag
      ? { cleanupLegacyWriteTag: prior.cleanupLegacyWriteTag }
      : {}),
    ...(prior?.anchorCleanupPending === true && incoming.anchorCleanupPending !== true
      ? { anchorCleanupPending: true }
      : {}),
  };
  const merged = existing.filter((m) => pendingRollbackMarkerKey(m) !== incomingKey);
  merged.push(nextEntry);
  if (merged.length > MAX_PENDING_ROLLBACK_MARKERS) {
    return merged.slice(merged.length - MAX_PENDING_ROLLBACK_MARKERS);
  }
  return merged;
}

function serializePendingRollbackMarkers(
  markers: readonly PersistedPendingRollbackMarker[],
): { markers: PersistedPendingRollbackMarker[] } {
  return { markers: [...markers] };
}

async function persistPendingRollbackMarker(
  manager: any,
  provider: CloudProvider,
  marker: PersistedPendingRollbackMarker,
): Promise<void> {
  const storageKey = pendingRollbackStorageKey(provider);
  let savedToLocalStorage = false;
  try {
    const existingLegacy = parsePendingRollbackMarkers(manager.loadFromStorage?.(storageKey));
    const nextLegacy = mergePendingRollbackMarker(existingLegacy, marker);
    savedToLocalStorage = manager.saveToStorage?.(
      storageKey,
      serializePendingRollbackMarkers(nextLegacy),
    ) !== false;
  } catch {
    savedToLocalStorage = false;
  }
  // Persist durably in IndexedDB alongside the baseline using CAS-merged sets
  // so overlapping cancellations (even with decreasing remote payload
  // timestamps) never discard each other's recovery intent.
  if (isSyncBlobIdbAvailable()) {
    const MAX_CAS_ATTEMPTS = 4;
    for (let attempt = 0; attempt < MAX_CAS_ATTEMPTS; attempt += 1) {
      let existingEncoded: string | null;
      try {
        existingEncoded = await idbGetSyncBlob(storageKey);
      } catch {
        if (!savedToLocalStorage) {
          console.warn(`[CloudSyncManager] Failed to persist pending rollback marker for ${provider}`);
        }
        break;
      }
      const existingMarkers = parsePendingRollbackMarkers(existingEncoded);
      const nextMarkers = mergePendingRollbackMarker(existingMarkers, marker);
      try {
        await commitSyncBaseline(
          [{
            key: storageKey,
            expected: existingEncoded,
            value: JSON.stringify(serializePendingRollbackMarkers(nextMarkers)),
          }],
          () => {},
        );
        return;
      } catch {
        if (attempt + 1 >= MAX_CAS_ATTEMPTS && !savedToLocalStorage) {
          console.warn(`[CloudSyncManager] Failed to persist pending rollback marker for ${provider}`);
        }
      }
    }
  }
}

async function recordPendingRollback(
  manager: any,
  provider: CloudProvider,
  entry: PendingCancellationRollback,
): Promise<void> {
  getPendingRollbackMap(manager).set(provider, entry);
  const prevWriteTag = entry.prevBase
    ? getWrittenSyncBaseTag(entry.prevBase, provider)
    : undefined;
  await persistPendingRollbackMarker(manager, provider, {
    writtenSyncedAt: entry.writtenBase.syncedAt,
    ...(entry.writtenWriteTag ? { writtenWriteTag: entry.writtenWriteTag } : {}),
    hasPrevBase: entry.prevBase !== null,
    prevSyncedAt: entry.prevBase?.syncedAt ?? null,
    ...(prevWriteTag ? { prevWriteTag } : {}),
    ...(entry.anchorCleanupPending === true ? { anchorCleanupPending: true } : {}),
  });
}

async function clearPendingRollback(
  manager: any,
  provider: CloudProvider,
  expectedWrittenSyncedAt?: number,
  options?: { clearAnchorPending?: boolean; expectedWriteTag?: string },
): Promise<void> {
  const clearAnchorPending = options?.clearAnchorPending === true;
  const expectedWriteTag = options?.expectedWriteTag;
  const matchesWriteIdentity = (marker: { writtenSyncedAt: number; writtenWriteTag?: string }): boolean => {
    if (marker.writtenSyncedAt !== expectedWrittenSyncedAt) return false;
    return expectedWriteTag
      ? marker.writtenWriteTag === expectedWriteTag
      : !marker.writtenWriteTag;
  };
  const shouldRemovePersisted = (marker: PersistedPendingRollbackMarker): boolean => (
    matchesWriteIdentity(marker)
    && (clearAnchorPending || marker.anchorCleanupPending !== true)
  );
  const currentPending = manager.pendingCancellationRollbacks instanceof Map
    ? (manager.pendingCancellationRollbacks.get(provider) as PendingCancellationRollback | undefined)
    : undefined;
  if (
    expectedWrittenSyncedAt === undefined
    || (
      currentPending
      && matchesWriteIdentity({
        writtenSyncedAt: currentPending.writtenBase.syncedAt,
        writtenWriteTag: currentPending.writtenWriteTag ?? getWrittenSyncBaseTag(currentPending.writtenBase, provider),
      })
    )
  ) {
    manager.pendingCancellationRollbacks?.delete(provider);
  }
  const storageKey = pendingRollbackStorageKey(provider);
  try {
    if (expectedWrittenSyncedAt === undefined) {
      manager.removeFromStorage?.(storageKey);
    } else {
      const existingLegacy = parsePendingRollbackMarkers(manager.loadFromStorage?.(storageKey));
      if (existingLegacy.some(shouldRemovePersisted)) {
        const remaining = existingLegacy.filter((m) => !shouldRemovePersisted(m));
        if (remaining.length === 0) {
          manager.removeFromStorage?.(storageKey);
        } else {
          manager.saveToStorage?.(storageKey, serializePendingRollbackMarkers(remaining));
        }
      }
    }
  } catch {
    // Ignore cleanup errors.
  }
  if (isSyncBlobIdbAvailable()) {
    if (expectedWrittenSyncedAt === undefined) {
      await deleteSyncBlobsFromIdb([storageKey]);
    } else {
      const MAX_CAS_ATTEMPTS = 4;
      for (let attempt = 0; attempt < MAX_CAS_ATTEMPTS; attempt += 1) {
        try {
          const encoded = await idbGetSyncBlob(storageKey);
          if (typeof encoded !== 'string') break;
          const existingMarkers = parsePendingRollbackMarkers(encoded);
          if (!existingMarkers.some(shouldRemovePersisted)) {
            break;
          }
          const remaining = existingMarkers.filter((m) => !shouldRemovePersisted(m));
          if (remaining.length === 0) {
            await deleteSyncBlobIfExpected(storageKey, encoded, () => {});
          } else {
            await commitSyncBaseline(
              [{
                key: storageKey,
                expected: encoded,
                value: JSON.stringify(serializePendingRollbackMarkers(remaining)),
              }],
              () => {},
            );
          }
          break;
        } catch {
          // Retry on CAS mismatch; ignore transient cleanup errors so a peer's
          // concurrently added or upgraded marker is never clobbered.
        }
      }
    }
  }
}

/**
 * Read pending rollback markers from BOTH IndexedDB and localStorage,
 * returning the deduplicated union of all valid markers so neither store can
 * shadow recovery intent recorded in the other.
 */
async function readPersistedPendingRollbackMarkers(
  manager: any,
  provider: CloudProvider,
): Promise<PersistedPendingRollbackMarker[]> {
  const storageKey = pendingRollbackStorageKey(provider);
  const byKey = new Map<string, PersistedPendingRollbackMarker>();

  if (isSyncBlobIdbAvailable()) {
    // Do NOT swallow IndexedDB read failures: if localStorage was full, the
    // durable marker exists only in IndexedDB, so an unreadable IDB must fail
    // closed rather than reporting confirmed absence.
    const encoded = await idbGetSyncBlob(storageKey);
    for (const marker of parsePendingRollbackMarkers(encoded)) {
      byKey.set(pendingRollbackMarkerKey(marker), marker);
    }
  }

  for (const marker of parsePendingRollbackMarkers(manager.loadFromStorage?.(storageKey))) {
    const key = pendingRollbackMarkerKey(marker);
    const existing = byKey.get(key);
    if (!existing) {
      byKey.set(key, marker);
    } else if (marker.anchorCleanupPending === true && existing.anchorCleanupPending !== true) {
      byKey.set(key, { ...existing, anchorCleanupPending: true });
    }
  }

  return Array.from(byKey.values());
}

/**
 * Strictly clear a provider's persisted merge baseline and anchor without
 * swallowing IndexedDB deletion failures. Used by cancellation rollback and
 * pending-rollback reconciliation so a failed IDB delete never clears the
 * pending recovery guard.
 */
async function clearProviderMergeStateStrict(
  manager: any,
  provider: CloudProvider,
  onBaselineCleared?: () => void,
): Promise<void> {
  const syncBaseKey = typeof manager.syncBaseKey === 'function'
    ? manager.syncBaseKey(provider)
    : null;
  const keys: string[] = [];
  if (syncBaseKey) {
    keys.push(syncBaseKey);
  }
  if (typeof manager.convergentProviderBaselineKey === 'function') {
    keys.push(manager.convergentProviderBaselineKey(provider));
  }
  const clearedIdb = keys.length > 0 && isSyncBlobIdbAvailable();
  if (clearedIdb) {
    await idbDeleteSyncBlobs(keys);
  }
  for (const key of keys) {
    try {
      manager.removeFromStorage?.(key);
    } catch (removeError) {
      if (
        (key !== syncBaseKey)
        || (clearedIdb && (typeof manager.loadFromStorage !== 'function' || manager.loadFromStorage(key) == null))
      ) {
        onBaselineCleared?.();
      }
      throw removeError;
    }
  }
  onBaselineCleared?.();
  manager.clearSyncAnchor?.(provider);
}

async function prepareAtomicAncestorRebind(
  manager: any,
  provider: CloudProvider,
  restoredSyncedAt: number,
  restoredWriteTag: string | undefined,
  excludeWriteTag?: string,
  expectedPrevWriteTag?: string,
): Promise<{
  markerReplacement: SyncBlobReplacement | null;
  applyLegacyRebind: () => void;
  cleanupLegacyOldTags: () => void;
}> {
  if (!restoredWriteTag) {
    return { markerReplacement: null, applyLegacyRebind: () => {}, cleanupLegacyOldTags: () => {} };
  }
  const storageKey = pendingRollbackStorageKey(provider);
  const idbEncoded = isSyncBlobIdbAvailable() ? await idbGetSyncBlob(storageKey) : null;
  const idbMarkers = parsePendingRollbackMarkers(idbEncoded);
  const legacyMarkers = parsePendingRollbackMarkers(manager.loadFromStorage?.(storageKey));

  const byKey = new Map<string, PersistedPendingRollbackMarker>();
  for (const m of idbMarkers) byKey.set(pendingRollbackMarkerKey(m), m);
  for (const m of legacyMarkers) {
    const k = pendingRollbackMarkerKey(m);
    if (!byKey.has(k)) byKey.set(k, m);
  }

  const matchingByTimestamp = Array.from(byKey.values()).filter((m) => (
    m.writtenSyncedAt === restoredSyncedAt
    && m.writtenWriteTag !== restoredWriteTag
    && (!excludeWriteTag || m.writtenWriteTag !== excludeWriteTag)
  ));
  // When the restored ancestor's exact write tag is known, rebind ONLY that
  // ancestor so distinct earlier markers sharing the same syncedAt are never
  // collapsed together. Without an explicit prevWriteTag, rebind at most the
  // single most recent candidate for the same reason.
  const ancestorMarkers = expectedPrevWriteTag
    ? matchingByTimestamp.filter((m) => m.writtenWriteTag === expectedPrevWriteTag)
    : matchingByTimestamp.slice(-1);
  if (ancestorMarkers.length === 0) {
    return { markerReplacement: null, applyLegacyRebind: () => {}, cleanupLegacyOldTags: () => {} };
  }

  const oldKeys = new Set(ancestorMarkers.map((m) => pendingRollbackMarkerKey(m)));
  const reboundAncestors = ancestorMarkers.map((m) => ({
    ...m,
    writtenWriteTag: restoredWriteTag,
  }));

  let nextIdbMarkers = idbMarkers.filter((m) => !oldKeys.has(pendingRollbackMarkerKey(m)));
  for (const rebound of reboundAncestors) {
    nextIdbMarkers = mergePendingRollbackMarker(nextIdbMarkers, rebound);
  }

  const markerReplacement: SyncBlobReplacement | null = isSyncBlobIdbAvailable()
    ? {
        key: storageKey,
        expected: idbEncoded,
        value: JSON.stringify(serializePendingRollbackMarkers(nextIdbMarkers)),
      }
    : null;

  const applyLegacyRebind = () => {
    try {
      let current = parsePendingRollbackMarkers(manager.loadFromStorage?.(storageKey));
      for (const rebound of reboundAncestors) {
        current = mergePendingRollbackMarker(current, rebound);
      }
      manager.saveToStorage?.(storageKey, serializePendingRollbackMarkers(current));
    } catch {
      // Ignore localStorage quota errors; atomic IDB commit is authoritative.
    }
  };

  const cleanupLegacyOldTags = () => {
    try {
      const current = parsePendingRollbackMarkers(manager.loadFromStorage?.(storageKey));
      const remaining = current.filter((m) => !oldKeys.has(pendingRollbackMarkerKey(m)));
      if (remaining.length === 0) {
        manager.removeFromStorage?.(storageKey);
      } else {
        manager.saveToStorage?.(storageKey, serializePendingRollbackMarkers(remaining));
      }
    } catch {
      // Ignore legacy cleanup errors.
    }
  };

  return { markerReplacement, applyLegacyRebind, cleanupLegacyOldTags };
}

async function prepareAnchorCleanupReplacement(
  provider: CloudProvider,
  marker: PersistedPendingRollbackMarker,
  rebind?: SyncBlobReplacement | null,
): Promise<SyncBlobReplacement> {
  const key = pendingRollbackStorageKey(provider);
  const expected = rebind ? rebind.expected : await idbGetSyncBlob(key);
  const existing = parsePendingRollbackMarkers(rebind ? rebind.value : expected);
  return {
    key,
    expected,
    value: JSON.stringify(serializePendingRollbackMarkers(mergePendingRollbackMarker(existing, {
      ...marker,
      anchorCleanupPending: true,
    }))),
  };
}

/**
 * Strictly read the persisted sync base without swallowing IndexedDB or
 * decryption errors. Returns `null` only when the base is confirmed absent.
 */
export async function readSyncBaseStrict(
  manager: any,
  provider: CloudProvider,
): Promise<SyncPayload | null> {
  const key = manager.state?.unlockedKey?.derivedKey;
  if (key && typeof manager.syncBaseKey === 'function') {
    const base = await readSyncBlobForSave(manager, manager.syncBaseKey(provider));
    if (base.encoded === null) return null;
    const decoded = await decryptLocalStorageValue<SyncPayload>(base.encoded, key);
    recordReadSyncBaseRaw(decoded, provider, base.encoded, key);
    recordWrittenSyncBaseTag(decoded, provider, base.encoded);
    return decoded;
  }
  if (
    manager.state?.securityState !== 'UNLOCKED'
    || Object.prototype.hasOwnProperty.call(manager.state ?? {}, 'unlockedKey')
    || manager.loadSyncBase === loadSyncBaseImpl
  ) {
    throw new Error('Sync base encryption key is unavailable');
  }
  if (typeof manager.loadSyncBase === 'function') {
    return await manager.loadSyncBase(provider);
  }
  throw new Error('Sync base loader is unavailable');
}

/**
 * Roll back an unapplied sync base persisted by a cancelled run.
 * Distinguishes an unreadable ownership check from a confirmed missing or
 * peer-replaced base, failing closed and recording a guarded recovery entry
 * when ownership cannot be verified or restoration fails.
 */
export async function rollbackCancelledProviderBaseImpl(
  this: any,
  params: {
    provider: CloudProvider;
    prevBase: SyncPayload | null;
    writtenBase: SyncPayload;
    writtenWriteTag?: string;
    initialConnection: ProviderConnection | undefined;
    resourceId: string | undefined;
    anchorCleanupPending?: boolean;
  },
): Promise<{ ok: true } | { ok: false; error: string }> {
  const {
    provider,
    writtenBase,
    initialConnection,
    resourceId,
    anchorCleanupPending,
  } = params;
  // Prefer the actual predecessor replaced when `writtenBase` was committed so
  // an overlapping peer rollback that completed before our write is never
  // overwritten by a stale pre-upload snapshot.
  const replacedPredecessor = getReplacedSyncBasePredecessor(writtenBase, provider);
  const prevBase = replacedPredecessor !== undefined
    ? (replacedPredecessor.encoded === null ? null : (replacedPredecessor.payload ?? params.prevBase))
    : params.prevBase;
  const writtenWriteTag = params.writtenWriteTag ?? getWrittenSyncBaseTag(writtenBase, provider);
  const matchesRollback = () => isSameProviderForRollback(
    this.state.providers[provider],
    initialConnection,
    resourceId,
  );
  if (!matchesRollback()) {
    await clearPendingRollback(this, provider, writtenBase.syncedAt, {
      clearAnchorPending: true,
      expectedWriteTag: writtenWriteTag,
    });
    return { ok: true };
  }

  if (anchorCleanupPending === true) {
    try {
      if (!prevBase && typeof this.convergentProviderBaselineKey === 'function') {
        const convKey = this.convergentProviderBaselineKey(provider);
        if (isSyncBlobIdbAvailable()) {
          await idbDeleteSyncBlobs([convKey]);
        }
        this.removeFromStorage?.(convKey);
      }
      this.clearSyncAnchor?.(provider);
      await clearPendingRollback(this, provider, writtenBase.syncedAt, {
        clearAnchorPending: true,
        expectedWriteTag: writtenWriteTag,
      });
      return { ok: true };
    } catch (anchorError) {
      if (!matchesRollback()) {
        await clearPendingRollback(this, provider, writtenBase.syncedAt, {
          clearAnchorPending: true,
          expectedWriteTag: writtenWriteTag,
        });
        return { ok: true };
      }
      await recordPendingRollback(this, provider, {
        prevBase,
        writtenBase,
        ...(writtenWriteTag ? { writtenWriteTag } : {}),
        initialConnection,
        resourceId,
        anchorCleanupPending: true,
      });
      const detail = anchorError instanceof Error ? anchorError.message : String(anchorError);
      return {
        ok: false,
        error: `Sync cancellation rollback failed: unable to invalidate sync anchor (${detail})`,
      };
    }
  }

  const key = this.state?.unlockedKey?.derivedKey;
  let currentBase: SyncPayload | null;
  let inspectedRaw: { storageKey: string; idb: string | null; legacy: unknown; encoded: string | null } | null = null;
  try {
    if (key && typeof this.syncBaseKey === 'function') {
      inspectedRaw = await readSyncBlobForSave(this, this.syncBaseKey(provider));
      currentBase = inspectedRaw.encoded === null
        ? null
        : await decodeLocalBase(inspectedRaw.encoded, key, provider);
    } else {
      currentBase = await readSyncBaseStrict(this, provider);
    }
  } catch (readError) {
    await recordPendingRollback(this, provider, {
      prevBase,
      writtenBase,
      ...(writtenWriteTag ? { writtenWriteTag } : {}),
      initialConnection,
      resourceId,
    });
    const detail = readError instanceof Error ? readError.message : String(readError);
    return {
      ok: false,
      error: `Sync cancellation rollback failed: unable to verify local sync baseline (${detail})`,
    };
  }

  const matchesWrittenIdentity = (
    base: SyncPayload | null,
    raw: { encoded: string | null } | null,
  ): boolean => {
    if (!base || base.syncedAt !== writtenBase.syncedAt || !cloudSyncPayloadsEqual(base, writtenBase)) {
      return false;
    }
    if (writtenWriteTag && raw) {
      return getWrittenSyncBaseTag(base, provider) === writtenWriteTag;
    }
    return true;
  };

  // A replacement may itself be cancelled. Keep our exact write's recovery
  // intent until it can no longer be restored from the encrypted archive.
  const deferReplacedWrite = async () => {
    if (writtenWriteTag && typeof this.syncSnapshotsKey === 'function') {
      await recordPendingRollback(this, provider, {
        prevBase, writtenBase, writtenWriteTag, initialConnection, resourceId,
      });
    } else {
      await clearPendingRollback(this, provider, writtenBase.syncedAt, { expectedWriteTag: writtenWriteTag });
    }
  };
  if (!matchesWrittenIdentity(currentBase, inspectedRaw)) {
    await deferReplacedWrite();
    return { ok: true };
  }

  const assertSameConnection = () => {
    if (!matchesRollback()) {
      throw new Error('Provider connection changed during cancellation rollback');
    }
  };
  let baselineUpdated = false;
  try {
    if (key && inspectedRaw) {
      const prevWriteTag = prevBase ? getWrittenSyncBaseTag(prevBase, provider) : undefined;
      const cleanupMarker: PersistedPendingRollbackMarker = {
        writtenSyncedAt: writtenBase.syncedAt,
        ...(writtenWriteTag ? { writtenWriteTag } : {}),
        hasPrevBase: prevBase !== null,
        prevSyncedAt: prevBase?.syncedAt ?? null,
        ...(prevWriteTag ? { prevWriteTag } : {}),
        ...(typeof inspectedRaw.legacy === 'string' && (!prevBase || inspectedRaw.legacy === inspectedRaw.encoded)
          ? { cleanupLegacyWriteTag: syncBaseWriteTag(inspectedRaw.legacy) }
          : {}),
      };
      const assertInspectedUnchanged = () => {
        assertSameConnection();
        if (this.state?.unlockedKey?.derivedKey !== key) {
          throw new Error('Sync base encryption key changed during cancellation rollback');
        }
        if ((this.loadFromStorage?.(inspectedRaw!.storageKey) ?? null) !== inspectedRaw!.legacy) {
          throw new Error('Legacy sync baseline changed during cancellation rollback');
        }
      };
      if (prevBase) {
        // Bind live restoration via CAS to the exact raw baseline inspected
        // during ownership verification so a peer window's newer commit during
        // decryption is never overwritten. Reuse the original ciphertext when
        // available so any overlapping ancestor rollback marker bound to the
        // ancestor's write tag retains ownership.
        const cachedPrevRaw = getReadSyncBaseRaw(prevBase, provider, key);
        const encryptedPrev = cachedPrevRaw ?? await encryptLocalStorageValue(withBaseIdentity(prevBase, prevWriteTag), key);
        const rebindPlan = cachedPrevRaw
          ? null
          : await prepareAtomicAncestorRebind(
              this,
              provider,
              prevBase.syncedAt,
              prevWriteTag ?? syncBaseWriteTag(encryptedPrev),
              writtenWriteTag,
              getWrittenSyncBaseTag(prevBase, provider),
            );
        rebindPlan?.applyLegacyRebind();
        const replacements: SyncBlobReplacement[] = [
          {
            key: inspectedRaw.storageKey,
            expected: inspectedRaw.idb,
            value: encryptedPrev,
          },
          await prepareAnchorCleanupReplacement(provider, cleanupMarker, rebindPlan?.markerReplacement),
        ];
        await commitSyncBaseline(
          replacements,
          assertInspectedUnchanged,
        );
        baselineUpdated = true;
        rebindPlan?.cleanupLegacyOldTags();
        if (inspectedRaw.legacy !== null && inspectedRaw.legacy === inspectedRaw.encoded) {
          try {
            if (this.loadFromStorage?.(inspectedRaw.storageKey) === inspectedRaw.legacy) {
              this.removeFromStorage?.(inspectedRaw.storageKey);
            }
          } catch {
            // Ignore legacy cleanup errors after IDB CAS commit succeeded.
          }
        }
        assertSameConnection();
        this.clearSyncAnchor?.(provider);
      } else {
        // Bind live no-ancestor deletion via CAS to the exact inspected record.
        await commitSyncBaseline(
          [
            { key: inspectedRaw.storageKey, expected: inspectedRaw.idb, value: null },
            await prepareAnchorCleanupReplacement(provider, cleanupMarker),
          ],
          assertInspectedUnchanged,
        );
        if (inspectedRaw.legacy !== null && (this.loadFromStorage?.(inspectedRaw.storageKey) ?? null) === inspectedRaw.legacy) {
          this.removeFromStorage?.(inspectedRaw.storageKey);
        }
        baselineUpdated = true;
        if (typeof this.convergentProviderBaselineKey === 'function') {
          const convKey = this.convergentProviderBaselineKey(provider);
          if (isSyncBlobIdbAvailable()) {
            await idbDeleteSyncBlobs([convKey]);
          }
          this.removeFromStorage?.(convKey);
        }
        assertSameConnection();
        this.clearSyncAnchor?.(provider);
      }
    } else if (prevBase) {
      await this.saveSyncBase(prevBase, provider, assertSameConnection);
      baselineUpdated = true;
      assertSameConnection();
      this.clearSyncAnchor?.(provider);
    } else {
      assertSameConnection();
      await clearProviderMergeStateStrict(this, provider, () => {
        baselineUpdated = true;
      });
    }
    await clearPendingRollback(this, provider, writtenBase.syncedAt, {
      clearAnchorPending: true,
      expectedWriteTag: writtenWriteTag,
    });
    return { ok: true };
  } catch (restoreError) {
    if (!matchesRollback()) {
      await clearPendingRollback(this, provider, writtenBase.syncedAt, {
        clearAnchorPending: true,
        expectedWriteTag: writtenWriteTag,
      });
      return { ok: true };
    }
    if (baselineUpdated) {
      // This rollback already restored or cleared the baseline, and the
      // follow-up anchor invalidation failed. Do not inspect latestBase and
      // mistake our own restored baseline for a peer-owned replacement: keep
      // recovery pending until clearSyncAnchor succeeds.
      await recordPendingRollback(this, provider, {
        prevBase,
        writtenBase,
        ...(writtenWriteTag ? { writtenWriteTag } : {}),
        initialConnection,
        resourceId,
        anchorCleanupPending: true,
      });
      const detail = restoreError instanceof Error ? restoreError.message : String(restoreError);
      return {
        ok: false,
        error: `Sync cancellation rollback failed: unable to invalidate sync anchor (${detail})`,
      };
    }
    try {
      let latestRaw: { encoded: string | null } | null = null;
      let latestBase: SyncPayload | null;
      if (key && typeof this.syncBaseKey === 'function') {
        latestRaw = await readSyncBlobForSave(this, this.syncBaseKey(provider));
        latestBase = latestRaw.encoded === null
          ? null
          : await decodeLocalBase(latestRaw.encoded, key, provider);
      } else {
        latestBase = await readSyncBaseStrict(this, provider);
      }
      const stillOwnedByCancelledRun = matchesWrittenIdentity(latestBase, latestRaw);
      if (!stillOwnedByCancelledRun) {
        await deferReplacedWrite();
        return { ok: true };
      }
      if (prevBase || (key && inspectedRaw)) {
        // An ancestral baseline existed (or we are on the CAS-guarded encrypted
        // path): never fall back to an unconditional delete that could bypass
        // CAS or discard an ancestor. Keep recovery pending for guarded retry.
        throw restoreError;
      }
      await clearProviderMergeStateStrict(this, provider, () => {
        baselineUpdated = true;
      });
      await clearPendingRollback(this, provider, writtenBase.syncedAt, {
        clearAnchorPending: true,
        expectedWriteTag: writtenWriteTag,
      });
      return { ok: true };
    } catch (recoveryError) {
      await recordPendingRollback(this, provider, {
        prevBase,
        writtenBase,
        ...(writtenWriteTag ? { writtenWriteTag } : {}),
        initialConnection,
        resourceId,
        ...(baselineUpdated ? { anchorCleanupPending: true } : {}),
      });
      const detail = recoveryError instanceof Error
        ? recoveryError.message
        : restoreError instanceof Error
          ? restoreError.message
          : String(restoreError);
      return {
        ok: false,
        error: `Sync cancellation rollback failed: unable to restore or clear local sync baseline (${detail})`,
      };
    }
  }
}

/**
 * Guarded pre-sync recovery for a provider whose previous cancellation
 * rollback failed closed. Throws (blocking further sync) until the unapplied
 * baseline is verified/restored or confirmed replaced.
 */
export async function reconcilePendingCancellationRollbackImpl(
  this: any,
  provider: CloudProvider,
): Promise<void> {
  const pending = this.pendingCancellationRollbacks instanceof Map
    ? (this.pendingCancellationRollbacks.get(provider) as PendingCancellationRollback | undefined)
    : undefined;
  if (pending) {
    const outcome = await rollbackCancelledProviderBaseImpl.call(this, {
      provider,
      ...pending,
    });
    if (!outcome.ok) {
      throw new Error(outcome.error);
    }
    // Fall through to check persisted markers in case a peer window recorded a
    // newer deferred cancellation rollback after superseding our in-memory one.
  }

  const MAX_RECONCILE_ROUNDS = 8;
  for (let round = 0; round < MAX_RECONCILE_ROUNDS; round += 1) {
    let persistedMarkers: PersistedPendingRollbackMarker[];
    try {
      persistedMarkers = await readPersistedPendingRollbackMarkers(this, provider);
    } catch (markerError) {
      const detail = markerError instanceof Error ? markerError.message : String(markerError);
      throw new Error(`Cannot sync until interrupted cancellation rollback recovers (${detail})`);
    }
    if (persistedMarkers.length === 0) {
      return;
    }

    const anchorCleanupMarkers = persistedMarkers.filter((m) => m.anchorCleanupPending === true);
    if (anchorCleanupMarkers.length > 0) {
      if (typeof this.syncBaseKey === 'function') {
        const storageKey = this.syncBaseKey(provider);
        const legacy = this.loadFromStorage?.(storageKey);
        if (typeof legacy === 'string' && anchorCleanupMarkers.some((marker) =>
          marker.cleanupLegacyWriteTag === syncBaseWriteTag(legacy))) {
          this.removeFromStorage?.(storageKey);
        }
      }
      if (
        anchorCleanupMarkers.some((m) => m.hasPrevBase === false)
        && typeof this.convergentProviderBaselineKey === 'function'
      ) {
        const convKey = this.convergentProviderBaselineKey(provider);
        if (isSyncBlobIdbAvailable()) {
          await idbDeleteSyncBlobs([convKey]);
        }
        this.removeFromStorage?.(convKey);
      }
      this.clearSyncAnchor?.(provider);
      for (const marker of anchorCleanupMarkers) {
        await clearPendingRollback(this, provider, marker.writtenSyncedAt, {
          clearAnchorPending: true,
          expectedWriteTag: marker.writtenWriteTag,
        });
      }
      continue;
    }

    const key = this.state?.unlockedKey?.derivedKey;
    let currentBase: SyncPayload | null;
    let inspectedRaw: { storageKey: string; idb: string | null; legacy: unknown; encoded: string | null } | null = null;
    try {
      if (key && typeof this.syncBaseKey === 'function') {
        inspectedRaw = await readSyncBlobForSave(this, this.syncBaseKey(provider));
        currentBase = inspectedRaw.encoded === null
          ? null
          : await decodeLocalBase(inspectedRaw.encoded, key, provider);
      } else {
        currentBase = await readSyncBaseStrict(this, provider);
      }
    } catch (readError) {
      const detail = readError instanceof Error ? readError.message : String(readError);
      throw new Error(`Cannot sync until interrupted cancellation rollback recovers (${detail})`);
    }

    const currentWriteTag = currentBase && inspectedRaw ? getWrittenSyncBaseTag(currentBase, provider) : undefined;
    const persistedMarker = currentBase
      ? persistedMarkers.find((m) => (
          m.writtenSyncedAt === currentBase!.syncedAt
          && (!m.writtenWriteTag || !currentWriteTag || m.writtenWriteTag === currentWriteTag)
        ))
      : undefined;

    if (!persistedMarker) {
      // A peer may roll back the current base to any of these ancestors.
      // Read strictly: a storage failure is not evidence of an empty archive.
      const archived = new Set<string>();
      if (key && currentBase && typeof this.syncSnapshotsKey === 'function' && persistedMarkers.some(m => m.writtenWriteTag)) {
        const history = await readSyncBlobForSave(this, this.syncSnapshotsKey(provider));
        if (history.encoded !== null) {
          const snapshots = await decryptLocalStorageValue<SyncSnapshotEntry[]>(history.encoded, key);
          for (const snapshot of snapshots) if (snapshot.writeTag) archived.add(snapshot.writeTag);
        }
        const latest = await readSyncBlobForSave(this, this.syncBaseKey(provider));
        if (latest.encoded !== inspectedRaw?.encoded) continue;
      }
      const retired = persistedMarkers.filter(m => !m.writtenWriteTag || !archived.has(m.writtenWriteTag));
      if (retired.length === 0) return;
      for (const stale of retired) {
        await clearPendingRollback(this, provider, stale.writtenSyncedAt, {
          expectedWriteTag: stale.writtenWriteTag,
        });
      }
      // Loop to re-read both stores in case a peer window recorded a new
      // recovery marker concurrently while we checked the baseline.
      continue;
    }

    const finalizeAnchorInvalidation = async () => {
      try {
        this.clearSyncAnchor?.(provider);
      } catch (anchorError) {
        await persistPendingRollbackMarker(this, provider, {
          ...persistedMarker,
          anchorCleanupPending: true,
        });
        throw anchorError;
      }
    };

    const isPersistedMarkerStillCurrent = async (): Promise<boolean> => {
      if (key && typeof this.syncBaseKey === 'function') {
        const latestRaw = await readSyncBlobForSave(this, this.syncBaseKey(provider));
        if (latestRaw.encoded === null) return false;
        const latestBase = await decodeLocalBase(latestRaw.encoded, key, provider);
        if (persistedMarker.writtenWriteTag && getWrittenSyncBaseTag(latestBase, provider) !== persistedMarker.writtenWriteTag) {
          return false;
        }
        return latestBase.syncedAt === persistedMarker.writtenSyncedAt;
      }
      const latestBase = await readSyncBaseStrict(this, provider);
      return Boolean(latestBase && latestBase.syncedAt === persistedMarker.writtenSyncedAt);
    };

    if (persistedMarker.hasPrevBase === false) {
      if (key && inspectedRaw) {
        // Guard no-ancestor deletion via CAS against the exact inspected raw
        // record so a peer window's newer baseline committed during decryption
        // is never deleted.
        try {
          const cleanup = await prepareAnchorCleanupReplacement(provider, {
            ...persistedMarker,
            ...(typeof inspectedRaw.legacy === 'string'
              ? { cleanupLegacyWriteTag: syncBaseWriteTag(inspectedRaw.legacy) }
              : {}),
          });
          await commitSyncBaseline([{ key: inspectedRaw.storageKey, expected: inspectedRaw.idb, value: null }, cleanup], () => {
            if (this.state?.unlockedKey?.derivedKey !== key) {
              throw new Error('Sync base encryption key changed during restart recovery');
            }
            if ((this.loadFromStorage?.(inspectedRaw!.storageKey) ?? null) !== inspectedRaw!.legacy) {
              throw new Error('Legacy sync baseline changed during restart recovery');
            }
          });
        } catch (casError) {
          if (!(await isPersistedMarkerStillCurrent())) {
            // Re-evaluate ownership against the new base and archive together.
            continue;
          }
          throw casError;
        }
        if (inspectedRaw.legacy !== null && (this.loadFromStorage?.(inspectedRaw.storageKey) ?? null) === inspectedRaw.legacy) {
          this.removeFromStorage?.(inspectedRaw.storageKey);
        }
        try {
          if (typeof this.convergentProviderBaselineKey === 'function') {
            const convKey = this.convergentProviderBaselineKey(provider);
            if (isSyncBlobIdbAvailable()) {
              await idbDeleteSyncBlobs([convKey]);
            }
            this.removeFromStorage?.(convKey);
          }
          this.clearSyncAnchor?.(provider);
        } catch (postCasError) {
          await persistPendingRollbackMarker(this, provider, {
            ...persistedMarker,
            anchorCleanupPending: true,
          });
          throw postCasError;
        }
      } else {
        const latestBase = await readSyncBaseStrict(this, provider);
        if (!latestBase || latestBase.syncedAt !== persistedMarker.writtenSyncedAt) {
          await clearPendingRollback(this, provider, persistedMarker.writtenSyncedAt, {
            expectedWriteTag: persistedMarker.writtenWriteTag,
          });
          continue;
        }
        let baselineCleared = false;
        try {
          await clearProviderMergeStateStrict(this, provider, () => {
            baselineCleared = true;
          });
        } catch (clearError) {
          if (baselineCleared) {
            await persistPendingRollbackMarker(this, provider, {
              ...persistedMarker,
              anchorCleanupPending: true,
            });
          }
          throw clearError;
        }
      }
    } else {
      // Preserve the pre-merge ancestral baseline across restarts by restoring
      // it from the encrypted snapshot history written by saveSyncBaseImpl.
      // Never delete the baseline and fall back to a no-base merge that could
      // overwrite unapplied remote field edits with local values.
      const snapshots = typeof this.loadSyncSnapshots === 'function'
        ? await this.loadSyncSnapshots(provider)
        : [];
      let matchingSnapshot: SyncSnapshotEntry | undefined;
      if (Array.isArray(snapshots)) {
        if (persistedMarker.prevWriteTag) {
          matchingSnapshot = snapshots.find((entry: SyncSnapshotEntry) => (
            entry?.payload && entry.writeTag === persistedMarker.prevWriteTag
          ));
        }
        if (!matchingSnapshot) {
          const timestampMatches = snapshots.filter((entry: SyncSnapshotEntry) => (
            entry?.payload
            && (persistedMarker.prevSyncedAt == null || entry.payload.syncedAt === persistedMarker.prevSyncedAt)
          ));
          if (timestampMatches.length === 1) {
            // Only fall back to a unique timestamp match when it does not carry
            // a conflicting write tag from a different baseline write.
            const candidate = timestampMatches[0];
            if (!persistedMarker.prevWriteTag || !candidate.writeTag) {
              matchingSnapshot = candidate;
            }
          } else if (timestampMatches.length > 1) {
            // If every matching snapshot has an identical payload (and none
            // contradicts prevWriteTag), it is unambiguous; otherwise fail closed.
            const firstPayload = timestampMatches[0].payload;
            const allIdentical = timestampMatches.every((entry: SyncSnapshotEntry) => (
              cloudSyncPayloadsEqual(entry.payload, firstPayload)
              && (!persistedMarker.prevWriteTag || !entry.writeTag)
            ));
            if (allIdentical) {
              matchingSnapshot = timestampMatches[0];
            }
          }
        }
      }
      if (!matchingSnapshot?.payload) {
        throw new Error(
          'Cannot sync until interrupted cancellation rollback recovers: previous baseline snapshot is unavailable',
        );
      }
      if (key && inspectedRaw) {
        // Bind restoration via CAS to the exact baseline inspected before
        // awaiting loadSyncSnapshots so a newer baseline committed by a peer
        // window during the await is never overwritten.
        try {
          // A live window may still own this write without a persisted marker.
          // Keep its original identity if the snapshot still uses the current key.
          let original: string | undefined;
          const encoded = matchingSnapshot.encodedBase;
          if (encoded && matchingSnapshot.writeTag && syncBaseWriteTag(encoded) === matchingSnapshot.writeTag) {
            try {
              const previous = await decryptLocalStorageValue<SyncPayload>(encoded, key);
              if (cloudSyncPayloadsEqual(previous, matchingSnapshot.payload)) original = encoded;
            } catch {
              // A key rotation can leave the nested ciphertext unreadable.
            }
          }
          const encryptedPrev = original ?? await encryptLocalStorageValue(withBaseIdentity(matchingSnapshot.payload, matchingSnapshot.writeTag), key);
          const restoredWriteTag = matchingSnapshot.writeTag ?? syncBaseWriteTag(encryptedPrev);
          const rebindPlan = await prepareAtomicAncestorRebind(
            this,
            provider,
            matchingSnapshot.payload.syncedAt,
            restoredWriteTag,
            persistedMarker.writtenWriteTag,
            persistedMarker.prevWriteTag,
          );
          rebindPlan.applyLegacyRebind();
          const replacements: SyncBlobReplacement[] = [
            {
              key: inspectedRaw.storageKey,
              expected: inspectedRaw.idb,
              value: encryptedPrev,
            },
            await prepareAnchorCleanupReplacement(provider, {
              ...persistedMarker,
              ...(typeof inspectedRaw.legacy === 'string' && inspectedRaw.legacy === inspectedRaw.encoded
                ? { cleanupLegacyWriteTag: syncBaseWriteTag(inspectedRaw.legacy) }
                : {}),
            }, rebindPlan.markerReplacement),
          ];
          await commitSyncBaseline(
            replacements,
            () => {
              if (this.state?.unlockedKey?.derivedKey !== key) {
                throw new Error('Sync base encryption key changed during restart recovery');
              }
              if ((this.loadFromStorage?.(inspectedRaw!.storageKey) ?? null) !== inspectedRaw!.legacy) {
                throw new Error('Legacy sync baseline changed during restart recovery');
              }
            },
          );
          rebindPlan.cleanupLegacyOldTags();
          if (inspectedRaw.legacy !== null && inspectedRaw.legacy === inspectedRaw.encoded) {
            try {
              if (this.loadFromStorage?.(inspectedRaw.storageKey) === inspectedRaw.legacy) {
                this.removeFromStorage?.(inspectedRaw.storageKey);
              }
            } catch {
              // Ignore legacy cleanup errors after IDB CAS commit succeeded.
            }
          }
        } catch (casError) {
          if (!(await isPersistedMarkerStillCurrent())) {
            // Re-evaluate ownership against the new base and archive together.
            continue;
          }
          throw casError;
        }
        await finalizeAnchorInvalidation();
      } else {
        const latestBase = await readSyncBaseStrict(this, provider);
        if (!latestBase || latestBase.syncedAt !== persistedMarker.writtenSyncedAt) {
          await clearPendingRollback(this, provider, persistedMarker.writtenSyncedAt, {
            expectedWriteTag: persistedMarker.writtenWriteTag,
          });
          continue;
        }
        await this.saveSyncBase(matchingSnapshot.payload, provider);
        await finalizeAnchorInvalidation();
      }
    }
    await clearPendingRollback(this, provider, persistedMarker.writtenSyncedAt, {
      clearAnchorPending: true,
      expectedWriteTag: persistedMarker.writtenWriteTag,
    });
  }

  throw new Error(
    'Cannot sync until interrupted cancellation rollback recovers: concurrent recovery contention',
  );
}

class ProviderConnectionChangedDuringSyncError extends Error {}

export function providerConnectionIdentity(connection: ProviderConnection | undefined): string {
  return JSON.stringify({
    account: connection?.account,
    config: connection?.config,
    credential: connection?.credential,
    resourceId: connection?.resourceId,
  });
}

function normalizeStableIdentityValue(input: unknown): unknown {
  if (Array.isArray(input)) return input.map(normalizeStableIdentityValue);
  if (input && typeof input === 'object') {
    return Object.fromEntries(
      Object.keys(input as Record<string, unknown>)
        .sort()
        .filter((key) => (input as Record<string, unknown>)[key] !== undefined)
        .map((key) => [key, normalizeStableIdentityValue((input as Record<string, unknown>)[key])]),
    );
  }
  return input;
}

/**
 * Check whether `current` still refers to the same provider account/config as
 * `initial` for cancellation-rollback ownership, allowing a previously unset
 * `resourceId` that this sync run itself lazily discovered or created.
 */
export function isSameProviderForRollback(
  current: ProviderConnection | undefined,
  initial: ProviderConnection | undefined,
  resolvedResourceId?: string | null,
): boolean {
  if (!current || !initial) return current === initial;
  const baseKey = (conn: ProviderConnection) => JSON.stringify({
    accountId: conn.account?.id ?? conn.account?.email ?? null,
    config: normalizeStableIdentityValue(conn.config ?? null),
    credential: conn.credential
      ? `${conn.credential.kind ?? ''}\0${conn.credential.id ?? ''}\0${conn.credential.key ?? ''}`
      : null,
  });
  if (baseKey(current) !== baseKey(initial)) return false;
  const currentId = current.resourceId ?? null;
  const initialId = initial.resourceId ?? null;
  if (currentId === initialId) return true;
  return initialId === null && Boolean(resolvedResourceId) && currentId === resolvedResourceId;
}

function persistedProviderIdentity(provider: CloudProvider, connection: ProviderConnection): string {
  const config = connection.config;
  let configIdentity: unknown = config;
  if (provider === 'webdav' && config && typeof config === 'object' && 'authType' in config) {
    configIdentity = {
      endpoint: config.endpoint,
      authType: config.authType,
      username: config.username,
      allowInsecure: config.allowInsecure,
    };
  } else if (provider === 's3' && config && typeof config === 'object' && 'bucket' in config) {
    configIdentity = {
      endpoint: config.endpoint,
      region: config.region,
      bucket: config.bucket,
      accessKeyId: config.accessKeyId,
      prefix: config.prefix,
      forcePathStyle: config.forcePathStyle,
      allowInsecure: config.allowInsecure,
    };
  }
  return JSON.stringify({
    accountId: connection.account?.id,
    resourceId: connection.resourceId,
    config: configIdentity,
    credential: connection.credential,
    hasConnectionData: connection.tokens != null
      || Object.prototype.hasOwnProperty.call(connection, 'config')
      || connection.credential != null,
  });
}

async function readSyncBlobForSave(manager: any, storageKey: string) {
  // An unreadable database is not an empty database. A write based on a
  // localStorage fallback could replace histories that exist only in IDB.
  let idb: string | null;
  try {
    idb = await idbGetSyncBlob(storageKey);
  } catch (error) {
    throw new Error(`Unable to persist local sync baseline in IndexedDB: ${error instanceof Error ? error.message : error}`, { cause: error });
  }
  const legacy: unknown = manager.loadFromStorage?.(storageKey) ?? null;
  const encoded = idb ?? legacy;
  if (encoded !== null && typeof encoded !== 'string') throw new Error(`Invalid encrypted sync record: ${storageKey}`);
  return { storageKey, idb, legacy, encoded: typeof encoded === 'string' ? encoded : null };
}

async function loadEncryptedSyncBlobWithMigration<T>(
  manager: any,
  storageKey: string,
  key: CryptoKey,
  isValid?: (value: T) => boolean,
): Promise<T | null> {
  let idbEncoded: string | null = null;
  let idbReadable = false;
  if (isSyncBlobIdbAvailable()) {
    try {
      idbEncoded = await idbGetSyncBlob(storageKey);
      idbReadable = true;
    } catch (error) {
      console.warn(
        `[CloudSyncManager] Failed to read ${storageKey} from IndexedDB; falling back to legacy localStorage`,
        error,
      );
    }
  }
  if (idbEncoded !== null) {
    const value = await decryptLocalStorageValue<T>(idbEncoded, key);
    if (isValid && !isValid(value)) return null;
    return value;
  }

  const legacyEncoded = typeof manager.loadFromStorage === 'function'
    ? (manager.loadFromStorage(storageKey) as unknown)
    : null;
  if (!legacyEncoded || typeof legacyEncoded !== 'string') return null;

  const decrypted = await decryptLocalStorageValue<T>(legacyEncoded, key);
  if (isValid && !isValid(decrypted)) return null;

  if (idbReadable) {
    const sourceIsCurrent = () => manager.loadFromStorage(storageKey) === legacyEncoded;
    let inserted: boolean;
    try {
      inserted = await idbPutSyncBlobIfAbsent(storageKey, legacyEncoded, sourceIsCurrent);
    } catch (migrateError) {
      console.warn(
        `[CloudSyncManager] Failed to migrate ${storageKey} to IndexedDB; keeping legacy localStorage copy`,
        migrateError,
      );
      return decrypted;
    }
    if (!inserted) {
      // Another window saved, cleared, or replaced the source during decryption.
      // Use its current value without attempting another migration on this read.
      const winner = (await idbGetSyncBlob(storageKey)) ?? manager.loadFromStorage(storageKey);
      if (typeof winner !== 'string') return null;
      const value = await decryptLocalStorageValue<T>(winner, key);
      return isValid && !isValid(value) ? null : value;
    }
    try {
      if (sourceIsCurrent()) manager.removeFromStorage?.(storageKey);
    } catch (removeError) {
      console.warn(
        `[CloudSyncManager] Failed to remove migrated legacy sync key ${storageKey}`,
        removeError,
      );
    }
  }
  return decrypted;
}

/** Accept an already-current provider file without minting a new revision. */
export async function tryAcceptIdenticalRemoteImpl(this: any,
  provider: CloudProvider,
  adapter: CloudAdapter,
  payload: SyncPayload,
  checkedRemoteFile: SyncedFile | undefined,
  syncSecurityGeneration: number | undefined,
  expectedProviderIdentity: string,
  syncSignal?: AbortSignal,
  onBaseWritten?: (written: SyncPayload) => void,
): Promise<SyncResult | null> {
  const signal = syncSignal ?? this.activeSyncAbortSignal;
  const assertNotCancelled = () => {
    if (signal?.aborted) {
      throw signal.reason ?? createSyncCancelledError();
    }
  };
  assertNotCancelled();
  // A first-party OAuth refresh starts an asynchronous connection save
  // during the remote check. Let that write settle before snapshotting
  // the sequence, so it is not mistaken for a competing account switch.
  const pendingProviderWrite = this.providerWritePending?.[provider];
  if (pendingProviderWrite) await pendingProviderWrite;
  const originalProviderWriteSeq = this.providerWriteSeq?.[provider] as number | undefined;
  let storedProviderFingerprint: string | null = null;
  const assertProviderConnectionUnchanged = (expectedWriteSeq = originalProviderWriteSeq) => {
    if (
      providerConnectionIdentity(this.state.providers[provider])
      !== expectedProviderIdentity
    ) {
      throw new ProviderConnectionChangedDuringSyncError(
        'Provider connection changed during sync; retry with its latest credentials',
      );
    }
    if (
      expectedWriteSeq != null
      && this.providerWriteSeq?.[provider] !== expectedWriteSeq
    ) {
      throw new ProviderConnectionChangedDuringSyncError(
        'Provider connection changed during sync; retry with its latest credentials',
      );
    }
    // Storage events arrive asynchronously in this window. Re-read the
    // persisted connection so a peer-window write is visible even before
    // its event has advanced providerWriteSeq here.
    if (
      storedProviderFingerprint !== null
      && persistedProviderIdentity(provider, this.loadProviderConnection(provider))
        !== storedProviderFingerprint
    ) {
      throw new ProviderConnectionChangedDuringSyncError(
        'Provider connection changed during sync; retry with its latest credentials',
      );
    }
  };
  // No-op guard (#3519): when the outgoing payload is already identical
  // to the provider's current remote payload, uploading would only mint
  // a fresh cloud revision for unchanged data. This is exactly what the
  // periodic remote check's download-remote round-trip and a smart-merge
  // without a real diff produce, so the cloud version inflated every
  // cycle while the app sat idle. Providers may hold the same payload at
  // different versions; requiring this remote version to match the global
  // local version would make them upload in turns forever.
  if (checkedRemoteFile) {
    let checkedRemotePayload: SyncPayload | null = null;
    try {
      assertSyncSecurityGeneration(this, syncSecurityGeneration);
      checkedRemotePayload = await EncryptionService.decryptPayload(
        checkedRemoteFile,
        this.masterPassword,
      );
      assertSyncSecurityGeneration(this, syncSecurityGeneration);
    } catch {
      assertSyncSecurityGeneration(this, syncSecurityGeneration);
      // A decrypt failure cannot prove equality. The normal upload path
      // still handles a real local edit, but persistence failures below
      // must stop instead of replacing a newer remote revision.
    }
    if (checkedRemotePayload) {
      const payloadMatches = cloudSyncPayloadsEqual(payload, checkedRemotePayload);
      const providerBase = payloadMatches ? await this.loadSyncBase(provider) : null;
      const deletionsCovered = payloadMatches && remoteCoversSyncDeletions(
        withSyncReliabilityMeta(payload, providerBase ?? checkedRemotePayload, {
          deviceId: this.state.deviceId,
          now: Date.now(),
        }),
        checkedRemotePayload,
      );
      // Materialized data can match while one provider still lacks a
      // deletion record needed to reject a stale copy on a later merge.
      if (payloadMatches && deletionsCovered) {
        assertSyncSecurityGeneration(this, syncSecurityGeneration);
        assertProviderConnectionUnchanged();
        // A cross-window storage event may already be decrypting when
        // this sync starts, so the write sequence alone can look stable
        // while in-memory credentials still lag the stored connection.
        if (typeof this.loadProviderConnection === 'function') {
          const rawStoredConnection = this.loadProviderConnection(provider);
          storedProviderFingerprint = persistedProviderIdentity(provider, rawStoredConnection);
          const storedConnection = await decryptProviderSecrets(rawStoredConnection);
          assertSyncSecurityGeneration(this, syncSecurityGeneration);
          assertProviderConnectionUnchanged();
          const identityFields = (connection: ProviderConnection) => JSON.stringify({
            account: connection.account,
            tokens: connection.tokens,
            config: connection.config,
            credential: connection.credential,
            resourceId: connection.resourceId,
          });
          if (identityFields(storedConnection) !== identityFields(this.state.providers[provider])) {
            throw new ProviderConnectionChangedDuringSyncError(
              'Provider connection changed during sync; retry with its latest credentials',
            );
          }
        }
        if (
          !providerBase
          || !cloudSyncPayloadsEqual(providerBase, checkedRemotePayload)
          || !remoteCoversSyncDeletions(checkedRemotePayload, providerBase)
        ) {
          const assertCanPersist = () => {
            assertNotCancelled();
            assertSyncSecurityGeneration(this, syncSecurityGeneration);
            assertProviderConnectionUnchanged();
          };
          assertCanPersist();
          await this.saveSyncBase(checkedRemotePayload, provider, assertCanPersist);
          onBaseWritten?.(checkedRemotePayload);
          assertNotCancelled();
          assertSyncSecurityGeneration(this, syncSecurityGeneration);
          assertProviderConnectionUnchanged();
        }
        // Mirror commitRemoteInspection/uploadToProvider: the preflight
        // download may have lazily discovered an existing gist/file and
        // exposed its ID via adapter.resourceId — persist it so a
        // restart does not lose the identity (GitHub then searches only
        // the first 100 matching gists and may miss the original
        // resource or create a duplicate).
        const resolvedResourceId = adapter.resourceId
          || this.state.providers[provider]?.resourceId
          || null;
        const assertCanPersistAnchor = () => {
          assertNotCancelled();
          assertSyncSecurityGeneration(this, syncSecurityGeneration);
          assertProviderConnectionUnchanged();
        };
        assertCanPersistAnchor();
        await this.saveSyncAnchor(provider, checkedRemoteFile, resolvedResourceId, assertCanPersistAnchor);
        assertNotCancelled();
        assertSyncSecurityGeneration(this, syncSecurityGeneration);
        assertProviderConnectionUnchanged();
        // Invalidate pending decrypts before taking the state snapshot.
        // A newer provider write is checked both before and after the
        // awaited save, so its credentials cannot be overwritten here.
        ++this.providerDecryptSeq[provider];
        const connection = {
          ...this.state.providers[provider],
          status: 'connected' as const,
          error: undefined,
          ...(resolvedResourceId ? { resourceId: resolvedResourceId } : {}),
          lastSync: Date.now(),
          lastSyncVersion: checkedRemoteFile.meta.version,
        };
        const assertCanPersistConnection = () => {
          assertNotCancelled();
          assertSyncSecurityGeneration(this, syncSecurityGeneration);
          assertProviderConnectionUnchanged(
            originalProviderWriteSeq == null ? undefined : originalProviderWriteSeq + 1,
          );
        };
        assertNotCancelled();
        await this.saveProviderConnection(
          provider, connection, undefined, assertCanPersistConnection, true,
        );
        assertNotCancelled();
        assertSyncSecurityGeneration(this, syncSecurityGeneration);
        if (
          originalProviderWriteSeq != null
          && this.providerWriteSeq?.[provider] !== originalProviderWriteSeq + 1
        ) {
          throw new ProviderConnectionChangedDuringSyncError(
            'Provider connection changed during sync; retry with its latest credentials',
          );
        }
        // Accepting an identical remote that is ahead of the local
        // version must advance the local version/timestamp too (as
        // commitRemoteInspection does). Otherwise the next local edit
        // derives baseVersion from the stale local version and mints a
        // lower revision than the accepted remote, regressing the cloud
        // file via the adapters' replacement uploads.
        this.state.localVersion = Math.max(
          this.state.localVersion ?? 0,
          checkedRemoteFile.meta.version,
        );
        this.state.localUpdatedAt = Math.max(
          this.state.localUpdatedAt ?? 0,
          checkedRemoteFile.meta.updatedAt,
        );
        this.state.remoteVersion = Math.max(
          this.state.remoteVersion ?? 0,
          checkedRemoteFile.meta.version,
        );
        this.state.remoteUpdatedAt = Math.max(
          this.state.remoteUpdatedAt ?? 0,
          checkedRemoteFile.meta.updatedAt,
        );
        // Discard any earlier provider-secret decrypt that could write
        // back a connection without the resource ID or sync version.
        // Mirror uploadToProvider's success path: clear the 'syncing'
        // status set during the preflight so the provider (and its
        // manual Sync button) does not stay stuck after a no-op sync.
        this.updateProviderStatus(provider, 'connected');
        this.state.providers[provider] = {
          ...this.state.providers[provider],
          ...(resolvedResourceId ? { resourceId: resolvedResourceId } : {}),
          lastSync: connection.lastSync,
          lastSyncVersion: checkedRemoteFile.meta.version,
        };
        this.saveSyncConfig();
        this.notifyStateChange();
        const noOpResult: SyncResult = {
          success: true,
          provider,
          action: 'none',
          version: checkedRemoteFile.meta.version,
        };
        this.emit({ type: 'SYNC_COMPLETED', provider, result: noOpResult });
        return noOpResult;
      }
    }
  }
  return null;
}

export async function syncAllProvidersImpl(this: any,
  inputPayload?: SyncPayload,
  opts: {
    overrideShrink?: boolean;
    conflictActionOverride?: CloudSyncConflictAction;
    applyConvergentPayload?: (
      payload: SyncPayload,
      commitReplica: () => Promise<void>,
    ) => Promise<void>;
  } = {},
): Promise<Map<CloudProvider, SyncResult>> {
    const results = new Map<CloudProvider, SyncResult>();
    let payload = inputPayload;
    let wasMerged = false;
    let hasDownloadedPayload = false;

    const convergentConfig = getConvergentSyncLocalConfig();
    if (convergentConfig.initialized && inputPayload) {
      if (convergentConfig.enabled) {
        return syncAllProvidersConvergentlyImpl.call(this, inputPayload, {
          ...opts,
          applyPayload: opts.applyConvergentPayload,
        });
      }
      const message = 'Convergent sync is paused on this device';
      for (const [provider, connection] of Object.entries(
        this.state.providers as Record<CloudProvider, ProviderConnection>,
      )) {
        if (!isProviderReadyForSync(connection)) continue;
        results.set(provider as CloudProvider, {
          success: false,
          provider: provider as CloudProvider,
          action: 'none',
          error: message,
        });
      }
      return results;
    }

    const overrideShrinkRequested = opts.overrideShrink === true;
    const syncSecurityGeneration = getSyncSecurityGeneration(this);
    const runSignal: AbortSignal | undefined = this.activeSyncAbortSignal;

    if (!payload) {
      // Caller should provide payload from app state
      return results;
    }

    if (this.state.securityState !== 'UNLOCKED') {
      return results; // Or throw? Caller handles it.
    }

    if (!this.masterPassword) {
      return results;
    }

    const connectedProviders = Object.entries(
      this.state.providers as Record<CloudProvider, ProviderConnection>,
    )
      .filter(([provider, connection]) => {
        if (!isProviderReadyForSync(connection)) return false;
        if (connection.status === 'error') {
          this.state.providers[provider as CloudProvider].status = 'connected';
          this.state.providers[provider as CloudProvider].error = undefined;
          // Clear cached adapter so a fresh one is created with current (decrypted) tokens
          this.adapters.delete(provider as CloudProvider);
        }
        return true;
      })
      .map(([p]) => p as CloudProvider);

    if (connectedProviders.length === 0) {
      return results;
    }

    // A token refresh may change credentials during the remote check without
    // changing the provider identity. Keep the identity seen by that check.
    this.state.lastError = null;
    this.state.syncState = 'SYNCING';

    // 1. Parallel Checks
    const checkTasks = connectedProviders.map(async (provider) => {
      try {
        if (runSignal?.aborted) {
          return { provider, cancelled: true as const };
        }
        // We handle connection error here to prevent one provider blocking others
        await reconcilePendingCancellationRollbackImpl.call(this, provider);
        const adapter = await this.getConnectedAdapter(provider);
        const providerIdentity = providerConnectionIdentity(this.state.providers[provider]);
        this.updateProviderStatus(provider, 'syncing');
        this.emit({ type: 'SYNC_STARTED', provider });

        assertSyncSecurityGeneration(this, syncSecurityGeneration);
        const check = await this.checkProviderConflict(provider, adapter, runSignal);
        assertSyncSecurityGeneration(this, syncSecurityGeneration);
        return { provider, adapter, check, providerIdentity };
      } catch (error) {
        if (isSyncCancelledError(error) || runSignal?.aborted) {
          if (this.state.providers[provider]?.status === 'syncing') {
            this.updateProviderStatus(provider, 'connected');
          }
          return { provider, cancelled: true as const };
        }
        return { provider, error: String(error) };
      }
    });

    const checkResults = await Promise.all(checkTasks);
    if (runSignal?.aborted) {
      for (const provider of connectedProviders) {
        if (this.state.providers[provider]?.status === 'syncing') {
          this.updateProviderStatus(provider, 'connected');
        }
        results.set(provider, {
          success: false,
          provider,
          action: 'none',
          cancelled: true,
        });
      }
      this.state.syncState = 'IDLE';
      this.state.lastError = null;
      this.notifyStateChange();
      return results;
    }

    if (payload.aiSessions === undefined) {
      let remoteSessions: SyncPayload['aiSessions'];
      for (const entry of checkResults) {
        if (entry.error || !entry.check?.remoteFile) continue;
        try {
          assertConvergentSyncWriteCompatible(entry.check.remoteFile.meta, payload);
          const remote = await EncryptionService.decryptPayload(entry.check.remoteFile, this.masterPassword);
          assertSyncSecurityGeneration(this, syncSecurityGeneration);
          if (remote.aiSessions !== undefined) {
            remoteSessions = mergeAiSessionLists(remoteSessions, remote.aiSessions);
          }
        } catch (error) {
          assertSyncSecurityGeneration(this, syncSecurityGeneration);
          // Leave conflicting/decrypt-failed files to the existing conflict
          // flow, including an explicit password-change overwrite choice.
          if (!entry.check.conflict) entry.error = String(error);
        }
      }
      if (remoteSessions !== undefined) payload = { ...payload, aiSessions: remoteSessions };
    }

    // 2. Analyze Results & Handle Conflicts — merge ALL conflicting providers
    //
    // Contract: every connected provider is assumed to mirror the *same*
    // logical vault. When providers hold divergent content (e.g. user
    // intentionally points GitHub and OneDrive at separate accounts with
    // different data), uploading the conflict-merged payload below will
    // overwrite provider-unique content on non-conflicting providers. A
    // proper fix requires per-provider compare-and-swap (follow-up work,
    // see I-1 and `docs/`). Until then, we log a diagnostic warning when
    // we detect cross-provider base divergence so the issue is visible in
    // support logs.
    const conflicts = checkResults.filter((r) => !r.error && r.check?.remoteFile && (
      r.check.conflict || isPreserveDeletionsStrategy(this.state.syncStrategy)
    ));

    // Instrumentation only — detect divergent provider bases (an
    // unsupported configuration). Cheap: bases are already persisted
    // and we only read their aggregate counts.
    if (checkResults.filter((r) => !r.error).length > 1) {
      try {
        const summaries = await Promise.all(
          checkResults
            .filter((r) => !r.error)
            .map(async (r) => {
              const base = await this.loadSyncBase(r.provider as CloudProvider);
              return {
                provider: r.provider,
                hosts: base?.hosts?.length ?? 0,
                keys: base?.keys?.length ?? 0,
                snippets: base?.snippets?.length ?? 0,
              };
            }),
        );
        const signatures = summaries.map((s) => `${s.hosts}/${s.keys}/${s.snippets}`);
        const allSame = signatures.every((sig) => sig === signatures[0]);
        if (!allSame) {
          console.warn(
            '[CloudSyncManager] syncAll: connected providers hold divergent bases (multi-account setup?). Uploading the conflict-merged payload will replace each provider\'s current remote. See I-7 in PR #720 for context.',
            summaries,
          );
          // Surface the same finding to the UI so multi-account / intentionally
          // diverged configurations can be warned visibly instead of silently
          // having one provider's data merged over another's (#779 follow-up).
          this.emit({
            type: 'PROVIDERS_DIVERGED',
            summaries: summaries.map((s) => ({
              provider: s.provider as CloudProvider,
              hosts: s.hosts,
              keys: s.keys,
              snippets: s.snippets,
            })),
          });
        }
      } catch (diagError) {
        // Non-fatal diagnostic; never let it block the sync.
        console.warn('[CloudSyncManager] syncAll: base-divergence check failed:', diagError);
      }
    }

    if (conflicts.length > 0) {
      const conflictAction = opts.conflictActionOverride
        ?? resolveCloudSyncConflictAction(this.state.syncStrategy, {
          hasConflict: true,
          hasRemoteFile: true,
        });

      if (conflictAction === 'download-remote') {
        const newestConflict = conflicts.reduce((latest, entry) => {
          const latestUpdatedAt = latest.check?.remoteFile?.meta.updatedAt ?? 0;
          const entryUpdatedAt = entry.check?.remoteFile?.meta.updatedAt ?? 0;
          return entryUpdatedAt > latestUpdatedAt ? entry : latest;
        });
        try {
          const remoteResult = await downloadRemoteForSyncAllImpl.call(
            this,
            newestConflict.provider as CloudProvider,
            newestConflict.check!.remoteFile!,
            syncSecurityGeneration,
            runSignal,
          );
          const sourceProvider = newestConflict.provider as CloudProvider;
          results.set(sourceProvider, remoteResult);
          if (remoteResult.mergedPayload) {
            payload = remoteResult.mergedPayload;
            hasDownloadedPayload = true;
          }

          for (const r of checkResults) {
            const provider = r.provider as CloudProvider;
            if (provider === sourceProvider) continue;
            if (r.check) {
              r.check.conflict = false;
            }
          }
        } catch (error) {
          if (isSyncCancelledError(error) || runSignal?.aborted) {
            for (const provider of connectedProviders) {
              if (this.state.providers[provider]?.status === 'syncing') {
                this.updateProviderStatus(provider, 'connected');
              }
              results.set(provider, {
                success: false,
                provider,
                action: 'none',
                cancelled: true,
              });
            }
            this.state.syncState = 'IDLE';
            this.state.lastError = null;
            this.notifyStateChange();
            return results;
          }
          const msg = String(error);
          this.state.syncState = 'ERROR';
          this.state.lastError = msg;
          this.updateProviderStatus(newestConflict.provider as CloudProvider, 'error', msg);
          this.emit({ type: 'SYNC_ERROR', provider: newestConflict.provider as CloudProvider, error: msg });
          results.set(newestConflict.provider as CloudProvider, {
            success: false,
            provider: newestConflict.provider as CloudProvider,
            action: 'none',
            error: msg,
          });
          return results;
        }
      }

      if (conflictAction === 'upload-local') {
        for (const r of checkResults) {
          if (r.check) r.check.conflict = false;
        }
      } else if (conflictAction === 'smart-merge') {
        // Three-way merge: incorporate remote data from every conflicting provider
        try {
          let merged = payload;
          for (const c of conflicts) {
            const providerBase = await this.loadSyncBase(c.provider as CloudProvider);
            const remoteRaw = await EncryptionService.decryptPayload(
              c.check!.remoteFile!,
              this.masterPassword,
            );
            const localHealed = healPoisonedSecretsForMerge(merged, remoteRaw, providerBase);
            const remotePayload = healPoisonedSecretsForMerge(
              remoteRaw,
              merged,
              providerBase,
            );
            assertSyncSecurityGeneration(this, syncSecurityGeneration);
            const result = mergeSyncPayloads(providerBase, localHealed, remotePayload, {
              preserveDeletions: isPreserveDeletionsStrategy(this.state.syncStrategy),
            });
            merged = result.payload;
          }
          const mergeResult = {
            payload: stripSyncPayloadEncryptedCredentials(merged),
          };

          console.info('[CloudSyncManager] syncAll: three-way merge completed');

          // Replace payload with merged payload for upload to all providers
          payload = mergeResult.payload;
          wasMerged = true;

          // Re-classify: all providers (including the conflicting one) should now upload
          // Clear the conflict check result so all go through the upload path
          for (const r of checkResults) {
            if (r.check) r.check.conflict = false;
          }
        } catch (mergeError) {
          assertSyncSecurityGeneration(this, syncSecurityGeneration);
          // Merge failed — fall back to conflict UI
          console.error('[CloudSyncManager] syncAll: merge failed', mergeError);
          const { provider, check } = conflicts[0];
          const remoteFile = check!.remoteFile!;
          let conflictSummary;
          try {
            assertSyncSecurityGeneration(this, syncSecurityGeneration);
            const base = await this.loadSyncBase(provider as CloudProvider);
            const remotePayload = await EncryptionService.decryptPayload(remoteFile, this.masterPassword);
            assertSyncSecurityGeneration(this, syncSecurityGeneration);
            conflictSummary = summarizeSyncChanges(
              base,
              payload,
              remotePayload,
            );
          } catch {
            conflictSummary = undefined;
          }
          assertSyncSecurityGeneration(this, syncSecurityGeneration);

          this.state.syncState = 'CONFLICT';
          this.state.currentConflict = {
            provider: provider as CloudProvider,
            localVersion: this.state.localVersion,
            localUpdatedAt: this.state.localUpdatedAt,
            localDeviceName: this.state.deviceName,
            remoteVersion: remoteFile.meta.version,
            remoteUpdatedAt: remoteFile.meta.updatedAt,
            remoteDeviceName: remoteFile.meta.deviceName,
            ...(conflictSummary ? { changeSummary: conflictSummary } : {}),
          };

          this.emit({
            type: 'CONFLICT_DETECTED',
            conflict: this.state.currentConflict,
          });

          for (const r of checkResults) {
            if (r.error) {
              results.set(r.provider as CloudProvider, {
                success: false,
                provider: r.provider as CloudProvider,
                action: 'none',
                error: r.error,
              });
              this.updateProviderStatus(r.provider as CloudProvider, 'error', r.error);
              this.emit({ type: 'SYNC_ERROR', provider: r.provider as CloudProvider, error: r.error });
            } else if (r.provider === conflicts[0].provider) {
              results.set(r.provider as CloudProvider, {
                success: false,
                provider: r.provider as CloudProvider,
                action: 'none',
                conflictDetected: true,
              });
            } else {
              this.updateProviderStatus(r.provider as CloudProvider, 'connected');
              results.set(r.provider as CloudProvider, {
                success: true,
                provider: r.provider as CloudProvider,
                action: 'none',
              });
            }
          }
          return results;
        }
      }
    }

    // Shrink guard (multi-provider): check the final outgoing payload against
    // each provider's stored base. If ANY provider would suffer a suspicious
    // shrink, block ALL uploads — the same payload goes to every provider, so
    // any one provider's "would lose too much" is a global block. Override flag
    // is one-shot and clears regardless of outcome.
    const shrinkSuspectByProvider: Array<{
      provider: CloudProvider;
      finding: Extract<ShrinkFinding, { suspicious: true }>;
    }> = [];
    const candidateProviders = checkResults
      .filter((r) => !r.error && !r.check?.conflict && r.adapter)
      .map((r) => r.provider as CloudProvider);
    for (const provider of candidateProviders) {
      const providerBase = await this.loadSyncBase(provider);
      // When no stored base exists, fall back to the remote payload fetched
      // during the parallel check above — the shrink guard needs a reference
      // or it fails open and lets degraded local state overwrite remote
      // (#779). checkResults carries the per-provider remoteFile already.
      let providerRemoteRef: SyncPayload | null = null;
      if (!providerBase) {
        const entry = checkResults.find((r) => r.provider === provider);
        const remoteFile = entry?.check?.remoteFile;
        if (remoteFile) {
          assertSyncSecurityGeneration(this, syncSecurityGeneration);
          try {
            providerRemoteRef = await EncryptionService.decryptPayload(
              remoteFile,
              this.masterPassword,
            );
          } catch {
            providerRemoteRef = null;
          }
          assertSyncSecurityGeneration(this, syncSecurityGeneration);
        }
      }
      const finding = detectSuspiciousShrink(payload, providerBase, providerRemoteRef);
      if (finding.suspicious) {
        shrinkSuspectByProvider.push({ provider, finding });
      }
    }
    if (runSignal?.aborted) {
      for (const provider of connectedProviders) {
        if (this.state.providers[provider]?.status === 'syncing') {
          this.updateProviderStatus(provider, 'connected');
        }
        results.set(provider, {
          success: false,
          provider,
          action: 'none',
          cancelled: true,
        });
      }
      this.state.syncState = 'IDLE';
      this.state.lastError = null;
      this.notifyStateChange();
      return results;
    }
    const shouldBlockAll = shrinkSuspectByProvider.length > 0 && !overrideShrinkRequested;
    const shouldForceAll = shrinkSuspectByProvider.length > 0 && overrideShrinkRequested;

    if (shouldBlockAll) {
      this.state.syncState = 'BLOCKED';
      this.state.lastShrinkFinding = shrinkSuspectByProvider[0].finding;
      for (const { provider, finding } of shrinkSuspectByProvider) {
        this.emit({ type: 'SYNC_BLOCKED_SHRINK', provider, finding });
        this.updateProviderStatus(provider, 'error', 'Sync blocked: would delete too much');
        results.set(provider, {
          success: false,
          provider,
          action: 'none',
          shrinkBlocked: true,
          finding,
        });
      }
      // Process check errors from the parallel check phase so a provider that
      // failed during checkProviderConflict is not silently dropped from results.
      checkResults.forEach((r) => {
        if (r.error) {
          results.set(r.provider as CloudProvider, {
            success: false,
            provider: r.provider as CloudProvider,
            action: 'none',
            error: r.error,
          });
          this.updateProviderStatus(r.provider as CloudProvider, 'error', r.error);
          this.emit({ type: 'SYNC_ERROR', provider: r.provider as CloudProvider, error: r.error });
        }
      });
      // Providers in candidateProviders that didn't trip the shrink check still
      // share the same payload — mark them as not-uploaded so the caller doesn't
      // think a "successful" no-op happened.
      const blockedProviders = new Set(shrinkSuspectByProvider.map((e) => e.provider));
      for (const provider of candidateProviders) {
        if (!results.has(provider) && !blockedProviders.has(provider)) {
          results.set(provider, {
            success: false,
            provider,
            action: 'none',
            error: 'Sync blocked: another provider would lose too much data',
          });
          this.updateProviderStatus(provider, 'error', 'Sync blocked due to peer provider');
        }
      }
      return results;
    }

    if (shouldForceAll) {
      for (const { provider, finding } of shrinkSuspectByProvider) {
        this.emit({ type: 'SYNC_FORCED', provider, finding });
      }
    }

    // 3. Encrypt Once
    const validUploads = checkResults.filter(
      (r) => !r.error && !r.check?.conflict && r.adapter
    ) as { provider: CloudProvider; adapter: CloudAdapter }[];

    if (validUploads.length === 0) {
      // Process errors if any
      checkResults.forEach((r) => {
        if (r.error) {
          results.set(r.provider as CloudProvider, {
            success: false,
            provider: r.provider as CloudProvider,
            action: 'none',
            error: r.error,
          });
          this.updateProviderStatus(r.provider as CloudProvider, 'error', r.error);
          this.emit({ type: 'SYNC_ERROR', provider: r.provider as CloudProvider, error: r.error });
        }
      });
      if (Array.from(results.values()).some((r) => r.success)) {
        this.exitBlockedState();
        this.state.syncState = 'IDLE';
      } else {
        this.state.syncState = 'ERROR';
      }
      this.notifyStateChange();
      return results;
    }

    // Use the highest version as base: either local or any remote that was merged
    // or forcibly overwritten. Explicit keep-local (conflictActionOverride
    // upload-local) can run while syncStrategy is still smartMerge; without
    // taking the remote version here, encryptPayload would mint local+1 and
    // regress past a higher conflicting remote (e.g. local v1 over remote v5).
    let baseVersion = this.state.localVersion;
    if (
      wasMerged
      || (
        conflicts.length > 0
        && (
          this.state.syncStrategy !== 'smartMerge'
          || opts.conflictActionOverride === 'upload-local'
        )
      )
    ) {
      for (const c of conflicts) {
        const rv = c.check?.remoteFile?.meta?.version ?? 0;
        if (rv > baseVersion) baseVersion = rv;
      }
    }
    // Multi-provider guard: one provider can take the identical-payload no-op
    // path below and advance the global version to a higher remote (e.g. v10)
    // while another provider still uploads from a stale shared base (v7 → v8).
    // Mint above the highest remote version observed during the check phase so
    // a replacement upload can never regress any provider's cloud file, and
    // so uploadToProvider cannot later lower the global version with a stale
    // revision (its state update is monotonic).
    for (const entry of checkResults) {
      const rv = entry.check?.remoteFile?.meta?.version ?? 0;
      if (rv > baseVersion) baseVersion = rv;
    }

    // 4. Parallel Uploads — each provider gets metadata derived from its own
    // base, then that exact payload is persisted as the provider base
    // inside uploadToProvider BEFORE the per-provider anchor advances.
    // Ordering matters: a crash between the two writes must leave the
    // stale anchor re-triggering inspection on next startup, not a
    // fresh anchor paired with a stale base.
    // Snapshot pre-upload bases before parallel uploads so that if this merged
    // run is cancelled after one provider succeeds (suppressing the local
    // apply in useAutoSync), we can restore that provider's base and clear its
    // anchor instead of letting the next sync treat remote-only items as local
    // deletions.
    const preUploadBases = new Map<CloudProvider, {
      base: SyncPayload | null;
      initialConnection: ProviderConnection | undefined;
      adapter: CloudAdapter;
      writtenBase: SyncPayload | null;
    }>();
    const requiresLocalApplyRollback = wasMerged || hasDownloadedPayload;
    if (requiresLocalApplyRollback) {
      for (const { provider, adapter } of validUploads) {
        let snapshotBase: SyncPayload | null;
        try {
          snapshotBase = await readSyncBaseStrict(this, provider);
        } catch (snapshotError) {
          const detail = snapshotError instanceof Error ? snapshotError.message : String(snapshotError);
          const msg = `Unable to read local sync baseline snapshot before upload: ${detail}`;
          this.state.syncState = 'ERROR';
          this.state.lastError = msg;
          this.updateProviderStatus(provider, 'error', msg);
          this.emit({ type: 'SYNC_ERROR', provider, error: msg });
          for (const connected of connectedProviders) {
            if (connected === provider) {
              results.set(connected, {
                success: false,
                provider: connected,
                action: 'none',
                error: msg,
              });
            } else {
              if (this.state.providers[connected]?.status === 'syncing') {
                this.updateProviderStatus(connected, 'connected');
              }
              results.set(connected, {
                success: false,
                provider: connected,
                action: 'none',
                error: 'Sync aborted: unable to snapshot peer baseline before upload',
              });
            }
          }
          this.notifyStateChange();
          return results;
        }
        const currentConn = this.state.providers[provider];
        preUploadBases.set(provider, {
          base: snapshotBase,
          initialConnection: currentConn ? { ...currentConn } : undefined,
          adapter,
          writtenBase: null,
        });
      }
    }

    const uploadTasks = validUploads.map(async ({ provider, adapter }) => {
      try {
        if (runSignal?.aborted) {
          if (this.state.providers[provider]?.status === 'syncing') {
            this.updateProviderStatus(provider, 'connected');
          }
          results.set(provider, {
            success: false,
            provider,
            action: 'none',
            cancelled: true,
          });
          return;
        }
        const entry = checkResults.find((result) => result.provider === provider);
        const checkedRemoteFile = entry?.check?.remoteFile;
        const rollbackSnapshot = preUploadBases.get(provider);
        const noOpResult = await tryAcceptIdenticalRemoteImpl.call(
          this, provider, adapter, payload, checkedRemoteFile,
          syncSecurityGeneration, entry?.providerIdentity ?? '', runSignal,
          (written) => {
            if (rollbackSnapshot) rollbackSnapshot.writtenBase = written;
          },
        );
        if (noOpResult) {
          results.set(provider, noOpResult);
          return;
        }
        assertConvergentSyncWriteCompatible(entry?.check?.remoteFile?.meta, payload);
        const providerBase = await this.loadSyncBase(provider);
        let providerRemoteRef: SyncPayload | null = null;
        if (!providerBase) {
          const remoteFile = entry?.check?.remoteFile;
          if (remoteFile) {
            assertSyncSecurityGeneration(this, syncSecurityGeneration);
            try {
              providerRemoteRef = await EncryptionService.decryptPayload(
                remoteFile,
                this.masterPassword,
              );
            } catch {
              providerRemoteRef = null;
            }
            assertSyncSecurityGeneration(this, syncSecurityGeneration);
          }
        }
        if (runSignal?.aborted) {
          if (this.state.providers[provider]?.status === 'syncing') {
            this.updateProviderStatus(provider, 'connected');
          }
          results.set(provider, {
            success: false,
            provider,
            action: 'none',
            cancelled: true,
          });
          return;
        }
        const providerPayload = withSyncReliabilityMeta(payload, providerBase ?? providerRemoteRef, {
          deviceId: this.state.deviceId,
          now: Date.now(),
        });
        const syncedFile = await EncryptionService.encryptPayload(
          providerPayload,
          this.masterPassword,
          this.state.deviceId,
          this.state.deviceName,
          appVersion,
          baseVersion
        );
        assertSyncSecurityGeneration(this, syncSecurityGeneration);
        if (rollbackSnapshot) rollbackSnapshot.writtenBase = providerPayload;
        const result = await this.uploadToProvider(
          provider,
          adapter,
          syncedFile,
          providerPayload,
          syncSecurityGeneration,
          runSignal,
        );
        results.set(provider, result);
      } catch (error) {
        if (isSyncCancelledError(error) || runSignal?.aborted) {
          if (this.state.providers[provider]?.status === 'syncing') {
            this.updateProviderStatus(provider, 'connected');
          }
          results.set(provider, {
            success: false,
            provider,
            action: 'none',
            cancelled: true,
          });
          return;
        }
        assertSyncSecurityGeneration(this, syncSecurityGeneration);
        const msg = String(error);
        this.state.lastError = msg;
        if (error instanceof ProviderConnectionChangedDuringSyncError) {
          // A storage-event decrypt may still be pending. Preserve its
          // sequence so it can apply the newer credentials when it finishes.
          this.state.providers[provider] = {
            ...this.state.providers[provider],
            provider,
            status: 'error',
            error: msg,
          };
          this.notifyStateChange();
        } else {
          this.updateProviderStatus(provider, 'error', msg);
        }
        this.emit({ type: 'SYNC_ERROR', provider, error: msg });
        results.set(provider, {
          success: false,
          provider,
          action: 'none',
          error: msg,
        });
      }
    });

    await Promise.all(uploadTasks);

    // 5. Final State Update
    const resultList = Array.from(results.values());
    const hasSuccess = resultList.some((r) => r.success);
    const hasConflict = resultList.some((r) => r.conflictDetected);
    const hasCancelled = resultList.some((r) => r.cancelled) || Boolean(runSignal?.aborted);
    if (hasCancelled) {
      // Cancellation suppresses the local apply in callers like useAutoSync.
      // If a merged upload already persisted its merged base/anchor on a
      // sibling provider before Stop, restore that provider's pre-upload base
      // and clear its anchor so the next retry re-inspects remote instead of
      // interpreting unapplied remote-only items as local deletions.
      const rollbackErrors = new Map<CloudProvider, string>();
      if (requiresLocalApplyRollback) {
        for (const [provider, snapshot] of preUploadBases) {
          const { base: prevBase, initialConnection, adapter, writtenBase } = snapshot;
          if (!writtenBase) continue;
          const rollbackOutcome = await rollbackCancelledProviderBaseImpl.call(this, {
            provider,
            prevBase,
            writtenBase,
            initialConnection,
            resourceId: adapter.resourceId,
          });
          if (!rollbackOutcome.ok) {
            rollbackErrors.set(provider, rollbackOutcome.error);
          }
        }
      }
      for (const provider of connectedProviders) {
        const rollbackError = rollbackErrors.get(provider);
        if (rollbackError) {
          this.updateProviderStatus(provider, 'error', rollbackError);
          this.emit({ type: 'SYNC_ERROR', provider, error: rollbackError });
          results.set(provider, {
            success: false,
            provider,
            action: 'none',
            cancelled: true,
            error: rollbackError,
          });
          continue;
        }
        if (this.state.providers[provider]?.status === 'syncing') {
          this.updateProviderStatus(provider, 'connected');
        }
        results.set(provider, {
          success: false,
          provider,
          action: 'none',
          cancelled: true,
        });
      }
      if (rollbackErrors.size > 0) {
        const firstRollbackError = rollbackErrors.values().next().value as string;
        this.state.syncState = 'ERROR';
        this.state.lastError = firstRollbackError;
      } else {
        this.state.syncState = 'IDLE';
        this.state.lastError = null;
      }
    } else if (hasConflict) {
      // Prefer CONFLICT over IDLE even when another provider succeeded, so the
      // conflict UI from uploadToProvider is not wiped by a mixed multi-provider run.
      this.state.syncState = 'CONFLICT';
      if (wasMerged && payload) {
        for (const [p, r] of results) {
          if (r.success) {
            results.set(p, { ...r, action: 'merge', mergedPayload: payload });
          }
        }
      }
    } else if (hasSuccess) {
      this.exitBlockedState();
      this.state.syncState = 'IDLE';
      this.state.lastShrinkFinding = undefined;

      // If a merge happened, attach the merged payload to successful results
      // so callers can apply remote additions to local state
      if (wasMerged && payload) {
        for (const [p, r] of results) {
          if (r.success) {
            results.set(p, { ...r, action: 'merge', mergedPayload: payload });
          }
        }
      }
    } else {
      this.state.syncState = 'ERROR';
      // lastError is set by uploadToProvider
    }
    this.notifyStateChange(); // Notify UI that sync is complete

    // Process errors from initial checks (if any)
    if (!hasCancelled) {
      checkResults.forEach((r) => {
        if (r.error) {
          results.set(r.provider as CloudProvider, {
            success: false,
            provider: r.provider as CloudProvider,
            action: 'none',
            error: r.error,
          });
          this.updateProviderStatus(r.provider as CloudProvider, 'error', r.error);
          this.emit({ type: 'SYNC_ERROR', provider: r.provider as CloudProvider, error: r.error });
        }
      });
    }

    return results;
  }

export function setDeviceNameImpl(this: any,name: string): void {
    this.state.deviceName = name;
    this.saveToStorage(SYNC_STORAGE_KEYS.DEVICE_NAME, name);
    this.notifyStateChange();
  }

export function setAutoSyncImpl(this: any,enabled: boolean, intervalMinutes?: number): void {
    this.state.autoSyncEnabled = enabled;
    const memoryKeys: Array<'autoSync' | 'interval'> = ['autoSync'];
    if (intervalMinutes) {
      this.state.autoSyncInterval = Math.max(
        SYNC_CONSTANTS.MIN_SYNC_INTERVAL,
        Math.min(SYNC_CONSTANTS.MAX_SYNC_INTERVAL, intervalMinutes)
      );
      memoryKeys.push('interval');
    }
    // Preference write: only the fields this setter owns — leave syncStrategy
    // (and interval when unchanged) to whatever is already persisted so another
    // window's concurrent edit is not overwritten by stale memory.
    this.saveSyncConfig({ preferencesFromMemory: true, memoryKeys });
    this.notifyStateChange(); // Notify UI of state change

    if (enabled && this.state.securityState === 'UNLOCKED') {
      this.startAutoSync();
    } else {
      this.stopAutoSync();
    }
  }

/**
 * No-op retained for compatibility with callers and test mocks.
 * Real periodic auto-sync is driven by `useAutoSync` (`application/state/useAutoSync.ts`);
 * `CloudSyncManager` only stores `autoSyncEnabled` / `autoSyncInterval` preferences.
 */
export function startAutoSyncImpl(): void {
    // Intentionally empty: avoid scheduling a dead interval that emits unconsumed SYNC_STARTED events.
}

export function stopAutoSyncImpl(): void {
    // Intentionally empty: no manager-owned auto-sync interval exists.
}

export function saveSyncConfigImpl(
    this: any,
    opts?: {
      preferencesFromMemory?: boolean;
      memoryKeys?: ReadonlyArray<'autoSync' | 'interval' | 'syncStrategy'>;
    },
  ): void {
    const preferencesFromMemory = opts?.preferencesFromMemory === true;
    const memoryKeys = opts?.memoryKeys;
    type StoredPrefs = {
      autoSync?: boolean;
      interval?: number;
      syncStrategy?: unknown;
    };
    type StoredConfig = StoredPrefs & {
      localVersion?: number;
      localUpdatedAt?: number;
      remoteVersion?: number;
      remoteUpdatedAt?: number;
    };

    const adoptPreferences = (nextPrefs: {
      autoSync: boolean;
      interval: number;
      syncStrategy: CloudSyncStrategy;
    }): boolean => {
      const autoSyncChanged = this.state.autoSyncEnabled !== nextPrefs.autoSync;
      const intervalChanged = this.state.autoSyncInterval !== nextPrefs.interval;
      const strategyChanged = this.state.syncStrategy !== nextPrefs.syncStrategy;
      this.state.autoSyncEnabled = nextPrefs.autoSync;
      this.state.autoSyncInterval = nextPrefs.interval;
      this.state.syncStrategy = nextPrefs.syncStrategy;
      if (autoSyncChanged) {
        if (nextPrefs.autoSync && this.state.securityState === 'UNLOCKED') {
          this.startAutoSync?.();
        } else {
          this.stopAutoSync?.();
        }
      }
      return autoSyncChanged || intervalChanged || strategyChanged;
    };

    const memoryPreferences = {
      autoSync: this.state.autoSyncEnabled,
      interval: this.state.autoSyncInterval,
      syncStrategy: this.state.syncStrategy,
    };

    // Preference writers only touch SYNC_PREFERENCES so a concurrent
    // version bump cannot re-enable auto-sync via a shared RMW blob (#2976).
    // When memoryKeys is set, merge owned fields onto the stored snapshot so
    // a strategy-only write cannot revive a stale autoSync from memory.
    if (preferencesFromMemory) {
      const storedPreferences = this.loadFromStorage?.(SYNC_STORAGE_KEYS.SYNC_PREFERENCES) as
        | StoredPrefs
        | null
        | undefined;
      const storedConfig = this.loadFromStorage?.(SYNC_STORAGE_KEYS.SYNC_CONFIG) as
        | StoredConfig
        | null
        | undefined;
      const nextPreferences = resolveSyncPreferencesForPersist({
        memory: memoryPreferences,
        stored: coalesceStoredSyncPreferences(storedPreferences, storedConfig),
        preferencesFromMemory: true,
        memoryKeys,
      });
      this.saveToStorage(SYNC_STORAGE_KEYS.SYNC_PREFERENCES, nextPreferences);
      return;
    }

    const storedPreferences = this.loadFromStorage?.(SYNC_STORAGE_KEYS.SYNC_PREFERENCES) as
      | StoredPrefs
      | null
      | undefined;
    const storedConfig = this.loadFromStorage?.(SYNC_STORAGE_KEYS.SYNC_CONFIG) as
      | StoredConfig
      | null
      | undefined;
    const hasSeparatePreferences = Boolean(
      storedPreferences && typeof storedPreferences === 'object',
    );

    const nextVersions = resolveSyncVersionsForPersist({
      localVersion: this.state.localVersion,
      localUpdatedAt: this.state.localUpdatedAt,
      remoteVersion: this.state.remoteVersion,
      remoteUpdatedAt: this.state.remoteUpdatedAt,
    });

    // Version-only saves never write SYNC_PREFERENCES. The dedicated key is
    // created only by preference writers (setAutoSync / setSyncStrategy).
    // A check-then-write migrate here can overwrite a concurrent
    // autoSync=false from another window (#2976).
    if (hasSeparatePreferences || !hasSyncPreferenceFields(storedConfig)) {
      this.saveToStorage(SYNC_STORAGE_KEYS.SYNC_CONFIG, nextVersions);
    } else {
      // Keep legacy preference fields in SYNC_CONFIG until a preference
      // writer splits them out. Take those fields from storage, never
      // from this window's possibly stale memory.
      const preservedPreferences = resolveSyncPreferencesForPersist({
        memory: memoryPreferences,
        stored: coalesceStoredSyncPreferences(null, storedConfig),
        preferencesFromMemory: false,
      });
      this.saveToStorage(SYNC_STORAGE_KEYS.SYNC_CONFIG, {
        ...preservedPreferences,
        ...nextVersions,
      });
    }

    // Re-read preferences after the version write so a toggle that landed
    // during the version persist window is adopted into this process.
    const latestPreferences = resolveSyncPreferencesForPersist({
      memory: memoryPreferences,
      stored: coalesceStoredSyncPreferences(
        this.loadFromStorage?.(SYNC_STORAGE_KEYS.SYNC_PREFERENCES) as StoredPrefs | null | undefined,
        this.loadFromStorage?.(SYNC_STORAGE_KEYS.SYNC_CONFIG) as StoredConfig | null | undefined,
      ),
      preferencesFromMemory: false,
    });
    const shouldNotifyPreferenceAdopt = adoptPreferences(latestPreferences);
    if (shouldNotifyPreferenceAdopt) {
      this.notifyStateChange?.();
    }
  }

export function syncBaseKeyImpl(this: any,provider?: CloudProvider): string {
    const suffix = provider ? `_${provider}` : '';
    return `${SYNC_STORAGE_KEYS.SYNC_BASE_PAYLOAD}${suffix}`;
  }

export function providerAccountIdKeyImpl(this: any,provider: CloudProvider): string {
    return `netcatty.sync.accountId.${provider}`;
  }

export function loadProviderAccountIdImpl(this: any,provider: CloudProvider): string | null {
    const stored = this.loadFromStorage(this.providerAccountIdKey(provider));
    return typeof stored === 'string' ? stored : null;
  }

export function saveProviderAccountIdImpl(this: any,provider: CloudProvider, id: string): void {
    this.saveToStorage(this.providerAccountIdKey(provider), id);
  }

export async function saveSyncBaseImpl(this: any,
  payload: SyncPayload,
  provider?: CloudProvider,
  assertCanPersist?: () => void,
): Promise<void> {
    const key = this.state.unlockedKey?.derivedKey;
    if (!key) {
      throw new Error('Sync base encryption key is unavailable');
    }
    const base = await readSyncBlobForSave(this, this.syncBaseKey(provider));
    const sources = [base];
    const encryptedBase = await encryptLocalStorageValue(payload, key);
    const replacements: SyncBlobReplacement[] = [{
      key: base.storageKey,
      expected: base.idb,
      value: encryptedBase,
    }];
    let replacedPreviousPayload: SyncPayload | null = null;
    if (base.encoded !== null && typeof this.syncSnapshotsKey === 'function') {
      const history = await readSyncBlobForSave(this, this.syncSnapshotsKey(provider));
      const previous = await decryptLocalStorageValue<SyncPayload>(base.encoded, key);
      replacedPreviousPayload = previous;
      recordReadSyncBaseRaw(previous, provider, base.encoded, key);
      recordWrittenSyncBaseTag(previous, provider, base.encoded);
      const snapshots = history.encoded === null
        ? []
        : await decryptLocalStorageValue<SyncSnapshotEntry[]>(history.encoded, key);
      if (!Array.isArray(snapshots)) throw new Error('Invalid sync snapshot history');
      const prevWriteTag = getWrittenSyncBaseTag(previous, provider);
      const entry: SyncSnapshotEntry = {
        id: `${Date.now()}-${Math.random().toString(36).slice(2, 10)}`,
        timestamp: Date.now(),
        ...(provider ? { provider } : {}),
        ...(prevWriteTag ? { writeTag: prevWriteTag, encodedBase: base.encoded } : {}),
        payload: previous,
      };
      sources.push(history);
      replacements.push({
        key: history.storageKey,
        expected: history.idb,
        value: await encryptLocalStorageValue([entry, ...snapshots].slice(0, SYNC_SNAPSHOT_LIMIT), key),
      });
    }

    await commitSyncBaseline(replacements, () => {
      assertCanPersist?.();
      if (this.state.unlockedKey?.derivedKey !== key) throw new Error('Sync base encryption key changed during save');
      for (const source of sources) {
        if ((this.loadFromStorage?.(source.storageKey) ?? null) !== source.legacy) {
          throw new Error('Legacy sync data changed during save. Retry sync.');
        }
      }
    });
    recordWrittenSyncBaseTag(payload, provider, encryptedBase, true);
    recordReplacedSyncBasePredecessor(payload, provider, {
      encoded: base.encoded,
      payload: replacedPreviousPayload,
      key,
    });
    for (const source of sources) {
      // Only reclaim the exact legacy copy incorporated into this commit.
      if (source.legacy === null || source.legacy !== source.encoded) continue;
      try {
        if (this.loadFromStorage?.(source.storageKey) === source.legacy) {
          this.removeFromStorage?.(source.storageKey);
        }
      } catch (error) {
        console.warn(`[CloudSyncManager] Failed to remove legacy sync key ${source.storageKey}`, error);
      }
    }
  }

export async function loadSyncBaseImpl(this: any,provider?: CloudProvider): Promise<SyncPayload | null> {
    const key = this.state.unlockedKey?.derivedKey;
    if (!key) return null;
    try {
      return await loadEncryptedSyncBlobWithMigration<SyncPayload>(
        this,
        this.syncBaseKey(provider),
        key,
      );
    } catch {
      return null;
    }
  }

export function syncSnapshotsKeyImpl(this: any,provider?: CloudProvider): string {
    const suffix = provider ? `_${provider}` : '';
    return `${SYNC_SNAPSHOTS_STORAGE_KEY}${suffix}`;
  }

export async function loadSyncSnapshotsImpl(this: any,provider?: CloudProvider): Promise<SyncSnapshotEntry[]> {
    const key = this.state.unlockedKey?.derivedKey;
    if (!key) return [];
    try {
      const snapshots = await loadEncryptedSyncBlobWithMigration<SyncSnapshotEntry[]>(
        this,
        this.syncSnapshotsKey(provider),
        key,
        (value) => Array.isArray(value),
      );
      return snapshots ?? [];
    } catch {
      return [];
    }
  }

export async function saveSyncSnapshotsImpl(this: any,
  snapshots: SyncSnapshotEntry[],
  provider?: CloudProvider,
  assertCanPersist?: () => void,
): Promise<void> {
    const key = this.state.unlockedKey?.derivedKey;
    if (!key) {
      throw new Error('Sync snapshot encryption key is unavailable');
    }
    const encrypted = await encryptLocalStorageValue(snapshots.slice(0, SYNC_SNAPSHOT_LIMIT), key);
    assertCanPersist?.();
    const storageKey = this.syncSnapshotsKey(provider);
    await idbPutSyncBlob(storageKey, encrypted, {
      assertCanWrite: assertCanPersist,
      errorLabel: 'sync snapshots',
    });
    try {
      this.removeFromStorage?.(storageKey);
    } catch (removeError) {
      console.warn(
        `[CloudSyncManager] Failed to remove legacy sync snapshots key ${storageKey}`,
        removeError,
      );
    }
  }

export function clearSyncBaseImpl(this: any): Promise<void> {
    const idbKeys = new Set<string>([
      SYNC_STORAGE_KEYS.SYNC_BASE_PAYLOAD,
      SYNC_SNAPSHOTS_STORAGE_KEY,
    ]);
    this.removeFromStorage(SYNC_STORAGE_KEYS.SYNC_BASE_PAYLOAD);
    if (typeof this.syncBaseKey === 'function') {
      const defaultBaseKey = this.syncBaseKey();
      if (defaultBaseKey) {
        idbKeys.add(defaultBaseKey);
        if (defaultBaseKey !== SYNC_STORAGE_KEYS.SYNC_BASE_PAYLOAD) {
          this.removeFromStorage(defaultBaseKey);
        }
      }
    }
    if (typeof this.syncSnapshotsKey === 'function') {
      const defaultSnapshotsKey = this.syncSnapshotsKey();
      idbKeys.add(defaultSnapshotsKey);
      this.removeFromStorage(defaultSnapshotsKey);
    }
    const providers = new Set<CloudProvider>([
      'github', 'google', 'onedrive', 'webdav', 's3',
    ]);
    for (const id of Object.keys(this.state?.providers ?? {})) {
      providers.add(id as CloudProvider);
    }
    if (typeof this.listRegisteredPluginProviderIds === 'function') {
      for (const id of this.listRegisteredPluginProviderIds()) {
        providers.add(id as CloudProvider);
      }
    }
    for (const p of providers) {
      const baseKey = this.syncBaseKey(p);
      idbKeys.add(baseKey);
      this.removeFromStorage(baseKey);
      const baselineKey = this.convergentProviderBaselineKey(p);
      idbKeys.add(baselineKey);
      this.removeFromStorage(baselineKey);
      idbKeys.add(convergentProviderBaselineIdentityKey(p));
      if (typeof this.syncSnapshotsKey === 'function') {
        const snapshotsKey = this.syncSnapshotsKey(p);
        idbKeys.add(snapshotsKey);
        this.removeFromStorage(snapshotsKey);
      }
    }
    this.clearSyncAnchor();
    return deleteSyncBlobsFromIdb([...idbKeys]).then(async () => {
      await pruneUnreferencedConvergentBaselineContents();
    });
  }

export function addSyncHistoryEntryImpl(this: any,entry: Omit<SyncHistoryEntry, 'id'>): void {
    const newEntry: SyncHistoryEntry = {
      ...entry,
      id: crypto.randomUUID(),
    };

    // Keep only the last 50 entries
    this.state.syncHistory = [newEntry, ...this.state.syncHistory].slice(0, 50);
    this.saveToStorage(SYNC_HISTORY_STORAGE_KEY, this.state.syncHistory);
    this.notifyStateChange(); // Notify UI of new history entry
  }

export function resetLocalVersionImpl(this: any): void {
    this.state.localVersion = 0;
    this.state.localUpdatedAt = 0;
    this.state.syncHistory = [];
    this.saveSyncConfig();
    this.saveToStorage(SYNC_HISTORY_STORAGE_KEY, []);
    void this.clearSyncBase();
    this.clearSyncAnchor();
    this.notifyStateChange();
  }
