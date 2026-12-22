/* eslint-disable @typescript-eslint/no-explicit-any */

import { syncBaseWriteTag, withBaseIdentity } from './syncBaseIdentity';
import {
  SYNC_STORAGE_KEYS,
  type CloudProvider,
  type ConvergentProviderBaselineV2,
  type ConvergentReplicaRecordV2,
  type MasterKeyConfig,
} from '../../../domain/sync';
import {
  assertValidConvergentSyncState,
  canonicalizeConvergentSyncState,
  stripConvergentSyncEnvelope,
} from '../../../domain/convergentSync';
import {
  decryptLocalStorageValue,
  encryptLocalStorageValue,
} from './encryptedLocalStorage';
import {
  commitSyncBaseline,
  idbDeleteSyncBlobs,
  idbGetSyncBlob,
  idbGetSyncBlobSnapshot,
  idbListSyncBlobKeysByPrefix,
  idbPruneUnreferencedBlobs,
  idbPutSyncBlob,
  idbPutSyncBlobsAtomic,
  idbPutSyncBlobIfAbsent,
  isSyncBlobIdbAvailable,
} from './syncBlobIdbStorage';

export const CONVERGENT_BASELINE_CONTENT_KEY_PREFIX = 'netcatty_convergent_sync_baseline_content_v2_';
const CONVERGENT_BASELINE_POINTER_PREFIX = `${SYNC_STORAGE_KEYS.CONVERGENT_PROVIDER_BASELINE}_`;

interface ConvergentBaselineRefEnvelope {
  __netcattyContentRef: 1;
  contentHash: string;
  meta: string;
}

interface ConvergentBaselineMetaV2 {
  contentHash: string;
  schemaVersion: 2;
  provider: CloudProvider;
  remoteVersion: number;
  remoteUpdatedAt: number;
  remoteDeviceId: string;
  syncedAt?: number;
}

interface ConvergentBaselineContentV2 {
  materializedPayload: Omit<ConvergentProviderBaselineV2['materializedPayload'], 'syncedAt'> & { syncedAt?: number };
  state: ConvergentProviderBaselineV2['state'];
}

export function convergentBaselineContentKey(contentHash: string): string {
  return `${CONVERGENT_BASELINE_CONTENT_KEY_PREFIX}${contentHash}`;
}

function parseConvergentBaselineRefEnvelope(raw: string): ConvergentBaselineRefEnvelope | null {
  if (!raw || raw[0] !== '{') return null;
  try {
    const parsed = JSON.parse(raw) as Partial<ConvergentBaselineRefEnvelope>;
    if (
      parsed
      && parsed.__netcattyContentRef === 1
      && typeof parsed.contentHash === 'string'
      && /^[0-9a-f]{64}$/.test(parsed.contentHash)
      && typeof parsed.meta === 'string'
      && parsed.meta.length > 0
    ) {
      return {
        __netcattyContentRef: 1,
        contentHash: parsed.contentHash,
        meta: parsed.meta,
      };
    }
  } catch {
    // Legacy inline records are raw Base64 ciphertext strings.
  }
  return null;
}

async function computeBaselineContentHash(content: ConvergentBaselineContentV2): Promise<string | null> {
  if (!globalThis.crypto?.subtle) return null;
  const bytes = new TextEncoder().encode(JSON.stringify(content));
  const digest = await globalThis.crypto.subtle.digest('SHA-256', bytes);
  return Array.from(new Uint8Array(digest))
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('');
}

/**
 * Best-effort garbage collection of shared convergent baseline content blobs
 * that are no longer referenced by any provider baseline pointer in IndexedDB.
 */
export async function pruneUnreferencedConvergentBaselineContents(
  protectContentKeys?: readonly string[],
): Promise<string[]> {
  if (!isSyncBlobIdbAvailable()) return [];
  try {
    return await idbPruneUnreferencedBlobs({
      pointerPrefix: CONVERGENT_BASELINE_POINTER_PREFIX,
      contentPrefix: CONVERGENT_BASELINE_CONTENT_KEY_PREFIX,
      extractReferencedKey: (pointerValue) => {
        const ref = parseConvergentBaselineRefEnvelope(pointerValue);
        return ref ? convergentBaselineContentKey(ref.contentHash) : null;
      },
      protectKeys: protectContentKeys,
    });
  } catch (error) {
    console.warn('[CloudSyncManager] Failed to prune unreferenced convergent baseline blobs', error);
    return [];
  }
}

/** Built-ins plus any dynamic plugin providers currently in manager state. */
function listedProviders(manager: any): CloudProvider[] {
  const fromState = Object.keys(manager?.state?.providers ?? {}) as CloudProvider[];
  if (fromState.length > 0) return fromState.sort();
  return ['github', 'google', 'onedrive', 'webdav', 's3'];
}

export function convergentProviderBaselineKeyImpl(this: any, provider: CloudProvider): string {
  return `${SYNC_STORAGE_KEYS.CONVERGENT_PROVIDER_BASELINE}_${provider}`;
}

function requireLocalEncryptionKey(manager: any): CryptoKey {
  const key = manager.state.unlockedKey?.derivedKey;
  if (!key) throw new Error('Convergent sync encryption key is unavailable');
  return key;
}

/**
 * A provider baseline is only trusted for the connection that produced it.
 * Released clients cannot clear IndexedDB, so a bucket/account change made by
 * an older client would otherwise leave the previous target's baseline trusted
 * after re-upgrade. New baselines stamp a hash of the current connection and
 * reads drop a baseline whose stamp no longer matches.
 */
export function convergentProviderBaselineIdentityKey(provider: CloudProvider): string {
  return `${SYNC_STORAGE_KEYS.CONVERGENT_PROVIDER_BASELINE}_${provider}:identity`;
}

function canonicalizeIdentityValue(input: unknown): unknown {
  if (Array.isArray(input)) return input.map(canonicalizeIdentityValue);
  if (input && typeof input === 'object') {
    const record = input as Record<string, unknown>;
    const normalized: Record<string, unknown> = {};
    for (const key of Object.keys(record).sort()) {
      const value = record[key];
      if (value !== undefined) {
        normalized[key] = canonicalizeIdentityValue(value);
      }
    }
    return normalized;
  }
  return input;
}

function currentProviderIdentity(
  manager: any,
  provider: CloudProvider,
  resourceIdOverride?: string | null,
): string | null {
  const connection = manager?.state?.providers?.[provider];
  if (!connection) return null;
  return JSON.stringify({
    accountId: connection.account?.id ?? null,
    config: canonicalizeIdentityValue(connection.config ?? null),
    credential: canonicalizeIdentityValue(connection.credential ?? null),
    resourceId: (resourceIdOverride || connection.resourceId) ?? null,
  });
}

async function providerIdentityHash(
  manager: any,
  provider: CloudProvider,
  resourceIdOverride?: string | null,
): Promise<string | null> {
  const identity = currentProviderIdentity(manager, provider, resourceIdOverride);
  if (identity === null) return null;
  const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(identity));
  return Array.from(new Uint8Array(digest), (byte) => byte.toString(16).padStart(2, '0')).join('');
}

/**
 * Convergent state outgrows the Chromium DOM Storage quota once AI chat
 * history is synced, so the encrypted replica and provider baselines live in
 * IndexedDB when it is available (#4661). A downgraded client may still write
 * a newer copy to localStorage, so reads merge both copies by freshness
 * instead of letting the IndexedDB copy unconditionally win.
 */
async function saveEncryptedConvergentRecord(
  manager: any,
  storageKey: string,
  encrypted: string,
  options: { idbLabel: string; localErrorMessage: string },
): Promise<void> {
  if (isSyncBlobIdbAvailable()) {
    await idbPutSyncBlob(storageKey, encrypted, { errorLabel: options.idbLabel });
    // Deliberately leave any legacy localStorage copy in place. An older
    // client may have written a newer record there after the last load;
    // readConvergentRecord removes it only after proving the IndexedDB copy
    // is at least as fresh.
    return;
  }
  if (manager.saveToStorage(storageKey, encrypted) === false) {
    throw new Error(options.localErrorMessage);
  }
}

type DecodeConvergentRecord<T> = (encoded: string, key: CryptoKey, linked?: string | null) => Promise<T>;

interface ConvergentRecordMergeOptions<T> {
  storageKey: string;
  decode: DecodeConvergentRecord<T>;
  resolveLinkedKey?: (value: string) => string | null;
  /** True when the localStorage copy is strictly newer than the IndexedDB copy. */
  isLegacyNewer: (candidate: T, current: T) => boolean;
  invalidLegacyMessage: string;
  /**
   * Keep a mirrored localStorage copy. Older clients can only read
   * localStorage, so the small convergent replica must stay readable there
   * across a rollback. Large provider baselines are not mirrored.
   */
  keepLegacyCopy: boolean;
  /** Rejects an IndexedDB copy that is no longer trusted for this connection. */
  validateIdbValue?: (value: T) => Promise<boolean>;
  /** Writes any sidecar state needed before a legacy value becomes authoritative. */
  beforePersistLegacy?: () => Promise<void>;
}

const MAX_MERGE_ATTEMPTS = 3;

function writeLegacyCopy(manager: any, storageKey: string, encoded: string): void {
  try {
    if ((manager.loadFromStorage(storageKey) as unknown) !== encoded) {
      manager.saveToStorage(storageKey, encoded);
    }
  } catch (writeError) {
    // Mirrors are best-effort: IndexedDB remains authoritative when the
    // localStorage quota is exhausted.
    console.warn(
      `[CloudSyncManager] Failed to mirror convergent sync record ${storageKey} to localStorage`,
      writeError,
    );
  }
}

function removeLegacyIfUnchanged(
  manager: any,
  storageKey: string,
  expectedEncoded: string,
): void {
  try {
    if ((manager.loadFromStorage(storageKey) as unknown) === expectedEncoded) {
      manager.removeFromStorage(storageKey);
    }
  } catch (removeError) {
    console.warn(
      `[CloudSyncManager] Failed to remove migrated legacy convergent sync key ${storageKey}`,
      removeError,
    );
  }
}

async function readConvergentRecordWithMerge<T>(
  manager: any,
  options: ConvergentRecordMergeOptions<T>,
): Promise<T | null> {
  const encryptionKey = requireLocalEncryptionKey(manager);
  const { storageKey, decode, isLegacyNewer } = options;
  const idbAvailable = isSyncBlobIdbAvailable();

  const readLegacy = async (): Promise<{ encoded: string; value: T } | null> => {
    const raw = manager.loadFromStorage(storageKey) as unknown;
    if (raw == null) return null;
    if (typeof raw !== 'string') throw new Error(options.invalidLegacyMessage);
    return { encoded: raw, value: await decode(raw, encryptionKey) };
  };

  for (let attempt = 0; attempt < MAX_MERGE_ATTEMPTS; attempt += 1) {
    let idbEncoded: string | null = null;
    let linked: string | null = null;
    let idbReadable = false;
    if (idbAvailable) {
      try {
        ({ value: idbEncoded, linked } = await idbGetSyncBlobSnapshot(storageKey, options.resolveLinkedKey));
        idbReadable = true;
      } catch (error) {
        console.warn(
          `[CloudSyncManager] Failed to read convergent sync record ${storageKey} from IndexedDB; falling back to legacy localStorage`,
          error,
        );
      }
    }

    let legacy: { encoded: string; value: T } | null = null;
    let legacyError: unknown = null;
    try {
      legacy = await readLegacy();
    } catch (error) {
      legacyError = error;
    }

    let idbValue: T | null = null;
    let idbDecodeError: unknown = null;
    if (idbEncoded !== null) {
      try {
        idbValue = await decode(idbEncoded, encryptionKey, linked);
      } catch (error) {
        idbDecodeError = error;
      }
    }

    if (idbValue === null && legacy === null) {
      if (idbDecodeError) throw idbDecodeError;
      if (legacyError) throw legacyError;
      return null;
    }

    if (idbValue !== null && options.validateIdbValue) {
      let trusted = false;
      try {
        trusted = await options.validateIdbValue(idbValue);
      } catch (validationError) {
        console.warn(
          `[CloudSyncManager] Failed to validate convergent sync record ${storageKey}; refusing to trust it`,
          validationError,
        );
      }
      if (!trusted) {
        // The IndexedDB copy belonged to a previous connection and was dropped
        // by validateIdbValue. Preserve any readable legacy record (for example
        // written by a downgraded client for the new connection) and let the
        // migration path below persist it with the current identity.
        idbValue = null;
        idbEncoded = null;
        idbDecodeError = null;
      }
    }

    if (idbValue === null) {
      if (idbReadable && legacy !== null) {
        if (idbDecodeError !== null && idbEncoded !== null) {
          console.warn(
            `[CloudSyncManager] Failed to decode IndexedDB copy of ${storageKey}; recovering readable legacy localStorage copy`,
            idbDecodeError,
          );
          try {
            await options.beforePersistLegacy?.();
            await commitSyncBaseline(
              [{ key: storageKey, expected: idbEncoded, value: legacy.encoded }],
              () => undefined,
            );
            if (idbEncoded && options.resolveLinkedKey?.(idbEncoded)) await pruneUnreferencedConvergentBaselineContents();
            if (options.keepLegacyCopy) {
              writeLegacyCopy(manager, storageKey, legacy.encoded);
            } else {
              removeLegacyIfUnchanged(manager, storageKey, legacy.encoded);
            }
          } catch (recoverError) {
            // Re-read if another writer updated IndexedDB concurrently; if
            // persistence keeps failing, the post-loop fallback still returns
            // the readable legacy value.
            console.warn(
              `[CloudSyncManager] Failed to replace unreadable IndexedDB copy of ${storageKey}; retrying`,
              recoverError,
            );
            continue;
          }
          return legacy.value;
        }
        try {
          await options.beforePersistLegacy?.();
          const migrated = await idbPutSyncBlobIfAbsent(
            storageKey,
            legacy.encoded,
            () => (manager.loadFromStorage(storageKey) as unknown) === legacy.encoded,
          );
          if (!migrated) {
            // A concurrent IndexedDB write appeared after our read; compare again.
            continue;
          }
          if (options.keepLegacyCopy) {
            writeLegacyCopy(manager, storageKey, legacy.encoded);
          } else {
            removeLegacyIfUnchanged(manager, storageKey, legacy.encoded);
          }
        } catch (migrateError) {
          // Keep using the readable local copy; the next read retries the
          // migration instead of failing the whole load on a transient write.
          console.warn(
            `[CloudSyncManager] Failed to migrate ${storageKey} to IndexedDB; keeping legacy localStorage copy`,
            migrateError,
          );
        }
      }
      return legacy?.value ?? null;
    }

    if (legacy === null) {
      if (legacyError !== null) {
        console.warn(
          `[CloudSyncManager] Failed to decode legacy localStorage copy of ${storageKey}; keeping readable IndexedDB copy`,
          legacyError,
        );
        if (options.keepLegacyCopy) {
          writeLegacyCopy(manager, storageKey, idbEncoded as string);
        } else {
          const rawLegacy = manager.loadFromStorage(storageKey) as unknown;
          if (typeof rawLegacy === 'string') {
            removeLegacyIfUnchanged(manager, storageKey, rawLegacy);
          }
        }
      } else if (options.keepLegacyCopy) {
        writeLegacyCopy(manager, storageKey, idbEncoded as string);
      }
      return idbValue;
    }

    if (!isLegacyNewer(legacy.value, idbValue)) {
      // The IndexedDB copy is current; the localStorage copy is a stale
      // fallback from an older client (or its mirror needs refreshing).
      if (options.keepLegacyCopy) {
        writeLegacyCopy(manager, storageKey, idbEncoded as string);
      } else {
        removeLegacyIfUnchanged(manager, storageKey, legacy.encoded);
      }
      return idbValue;
    }

    if (!idbReadable) {
      // Cannot persist the newer local copy; still return it rather than
      // hiding the newest write behind a stale/unreadable IndexedDB record.
      return legacy.value;
    }

    try {
      // Compare-and-swap so a concurrent writer cannot be overwritten, then
      // reclaim the legacy key only when it is still the value we migrated.
      await options.beforePersistLegacy?.();
      await commitSyncBaseline(
        [{ key: storageKey, expected: idbEncoded, value: legacy.encoded }],
        () => undefined,
      );
      if (idbEncoded && options.resolveLinkedKey?.(idbEncoded)) await pruneUnreferencedConvergentBaselineContents();
    } catch {
      // IndexedDB changed between our read and commit; merge the new winner.
      continue;
    }
    if (options.keepLegacyCopy) {
      writeLegacyCopy(manager, storageKey, legacy.encoded);
    } else {
      removeLegacyIfUnchanged(manager, storageKey, legacy.encoded);
    }
    return legacy.value;
  }

  // Sustained contention: return the newest readable copy without mutating.
  const legacy = await readLegacy().catch(() => null);
  let idbValue: T | null = null;
  if (idbAvailable) {
    try {
      const { value: idbEncoded, linked } = await idbGetSyncBlobSnapshot(storageKey, options.resolveLinkedKey);
      if (idbEncoded !== null) idbValue = await decode(idbEncoded, encryptionKey, linked);
    } catch {
      // Fall back to the legacy copy.
    }
  }
  if (idbValue === null) return legacy?.value ?? null;
  if (legacy === null) return idbValue;
  return isLegacyNewer(legacy.value, idbValue) ? legacy.value : idbValue;
}

async function decodeConvergentReplica(
  encoded: string,
  key: CryptoKey,
): Promise<ConvergentReplicaRecordV2> {
  const record = await decryptLocalStorageValue<ConvergentReplicaRecordV2>(encoded, key);
  if (record?.schemaVersion !== 2 || !Number.isFinite(record.updatedAt)) {
    throw new Error('Convergent replica record has an unsupported schema');
  }
  assertValidConvergentSyncState(record.state);
  return {
    schemaVersion: 2,
    state: canonicalizeConvergentSyncState(record.state),
    updatedAt: record.updatedAt,
  };
}

async function mirrorReplicaIfNotNewer(
  manager: any,
  storageKey: string,
  encrypted: string,
  updatedAt: number,
  key: CryptoKey,
  previousIdbEncoded: string | null = null,
): Promise<void> {
  const legacyRaw = manager.loadFromStorage(storageKey) as unknown;
  if (typeof legacyRaw === 'string' && legacyRaw !== previousIdbEncoded) {
    try {
      const legacy = await decodeConvergentReplica(legacyRaw, key);
      // Preserve an independent newer write made by a downgraded client.
      if (legacy.updatedAt > updatedAt) return;
    } catch {
      // Never overwrite a local copy we cannot evaluate.
      return;
    }
  }
  writeLegacyCopy(manager, storageKey, encrypted);
}

export async function saveConvergentReplicaImpl(
  this: any,
  record: ConvergentReplicaRecordV2,
): Promise<void> {
  if (record.schemaVersion !== 2) throw new Error('Unsupported convergent replica schema');
  assertValidConvergentSyncState(record.state);
  const storageKey = SYNC_STORAGE_KEYS.CONVERGENT_REPLICA;
  const encryptionKey = requireLocalEncryptionKey(this);
  const idbAvailable = isSyncBlobIdbAvailable();
  let previousIdbEncoded: string | null = null;
  let monotonicUpdatedAt = record.updatedAt;
  if (idbAvailable) {
    try {
      previousIdbEncoded = await idbGetSyncBlob(storageKey);
      if (previousIdbEncoded !== null) {
        const previousIdb = await decodeConvergentReplica(previousIdbEncoded, encryptionKey);
        if (previousIdb.updatedAt >= monotonicUpdatedAt) {
          monotonicUpdatedAt = previousIdb.updatedAt + 1;
        }
      }
    } catch {
      // Ignore unreadable prior IndexedDB copies; we are replacing them with
      // the freshly persisted replica.
    }
  }
  const normalized: ConvergentReplicaRecordV2 = {
    schemaVersion: 2,
    state: canonicalizeConvergentSyncState(record.state),
    updatedAt: monotonicUpdatedAt,
  };
  const encrypted = await encryptLocalStorageValue(normalized, encryptionKey);
  if (idbAvailable) {
    await idbPutSyncBlob(storageKey, encrypted, { errorLabel: 'convergent sync replica' });
    // Older clients can only read localStorage, so keep the small replica
    // mirrored there unless they wrote something newer.
    await mirrorReplicaIfNotNewer(
      this,
      storageKey,
      encrypted,
      normalized.updatedAt,
      encryptionKey,
      previousIdbEncoded,
    );
    return;
  }
  if (this.saveToStorage(storageKey, encrypted) === false) {
    throw new Error('Unable to persist convergent sync replica');
  }
}

export async function loadConvergentReplicaImpl(this: any): Promise<ConvergentReplicaRecordV2 | null> {
  return readConvergentRecordWithMerge<ConvergentReplicaRecordV2>(this, {
    storageKey: SYNC_STORAGE_KEYS.CONVERGENT_REPLICA,
    decode: decodeConvergentReplica,
    isLegacyNewer: (candidate, current) => candidate.updatedAt > current.updatedAt,
    invalidLegacyMessage: 'Convergent replica record is invalid',
    keepLegacyCopy: true,
  });
}

function decodeConvergentBaseline(
  provider: CloudProvider,
): DecodeConvergentRecord<ConvergentProviderBaselineV2> {
  return async (encoded, key, contentEncoded) => {
    const ref = parseConvergentBaselineRefEnvelope(encoded);
    if (ref) {
      const meta = await decryptLocalStorageValue<ConvergentBaselineMetaV2>(ref.meta, key);
      if (meta?.schemaVersion !== 2 || meta.provider !== provider) {
        throw new Error(`Convergent baseline for ${provider} has an unsupported schema`);
      }
      if (contentEncoded == null) {
        throw new Error(`Missing shared convergent baseline content blob for ${provider}`);
      }
      const content = await decryptLocalStorageValue<ConvergentBaselineContentV2>(contentEncoded, key);
      if (meta.contentHash !== ref.contentHash || await computeBaselineContentHash(content) !== meta.contentHash) {
        throw new Error(`Shared convergent baseline content mismatch for ${provider}`);
      }
      // Earlier references stored the timestamp in the content itself.
      const syncedAt = meta.syncedAt ?? content.materializedPayload.syncedAt;
      if (typeof syncedAt !== 'number') throw new Error('Missing baseline upload timestamp');
      assertValidConvergentSyncState(content.state);
      return {
        schemaVersion: meta.schemaVersion,
        provider: meta.provider,
        remoteVersion: meta.remoteVersion,
        remoteUpdatedAt: meta.remoteUpdatedAt,
        remoteDeviceId: meta.remoteDeviceId ?? '',
        materializedPayload: stripConvergentSyncEnvelope({ ...content.materializedPayload, syncedAt }),
        state: canonicalizeConvergentSyncState(content.state),
      };
    }

    const baseline = await decryptLocalStorageValue<ConvergentProviderBaselineV2>(encoded, key);
    if (baseline?.schemaVersion !== 2 || baseline.provider !== provider) {
      throw new Error(`Convergent baseline for ${provider} has an unsupported schema`);
    }
    assertValidConvergentSyncState(baseline.state);
    return {
      ...baseline,
      materializedPayload: stripConvergentSyncEnvelope(baseline.materializedPayload),
      state: canonicalizeConvergentSyncState(baseline.state),
    };
  };
}

// Rotation writes several records before publishing the new key. A baseline
// queued during that interval must not overwrite already rotated content.
let activeRotations = 0;

// Separate from the outer sync lock: baseline saves already run inside it.
// The config check alone cannot see a peer mid-rotation before publication.
async function withBaselineKeyLock(mode: LockMode, task: () => Promise<void>): Promise<void> {
  const locks = globalThis.navigator?.locks;
  if (!locks) return task();
  await locks.request('netcatty:baseline-key', { mode, ifAvailable: true }, async lock => {
    if (!lock) throw new Error('Sync storage is busy saving baselines or rotating the master key');
    await task();
  });
}

export async function saveConvergentProviderBaselineImpl(
  this: any,
  baseline: ConvergentProviderBaselineV2,
  options?: { resourceId?: string | null },
): Promise<void> {
  const key = requireLocalEncryptionKey(this);
  return withBaselineKeyLock('shared', () => saveBaseline.call(this, key, baseline, options));
}

async function saveBaseline(
  this: any,
  encryptionKey: CryptoKey,
  baseline: ConvergentProviderBaselineV2,
  options?: { resourceId?: string | null },
): Promise<void> {
  if (baseline.schemaVersion !== 2) throw new Error('Unsupported convergent baseline schema');
  assertValidConvergentSyncState(baseline.state);
  const normalized: ConvergentProviderBaselineV2 = {
    ...baseline,
    materializedPayload: stripConvergentSyncEnvelope(baseline.materializedPayload),
    state: canonicalizeConvergentSyncState(baseline.state),
  };
  const storageKey = this.convergentProviderBaselineKey(baseline.provider);

  if (isSyncBlobIdbAvailable()) {
    const generation = this.getSyncSecurityGeneration?.();
    const storedConfig = this.loadFromStorage(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG) as MasterKeyConfig | null;
    const previousConfig = JSON.stringify(storedConfig);
    // A peer may have rotated the key before this window receives its storage event.
    const localConfig = this.state.masterKeyConfig as MasterKeyConfig | null;
    if (localConfig && (!storedConfig || localConfig.verificationHash !== storedConfig.verificationHash
      || localConfig.salt !== storedConfig.salt || localConfig.kdf !== storedConfig.kdf
      || localConfig.kdfIterations !== storedConfig.kdfIterations)) {
      throw new Error('Master key changed before saving a shared baseline');
    }
    const identity = await providerIdentityHash(this, baseline.provider, options?.resourceId);
    // Retries at different times can still share the same vault and replica.
    const { syncedAt, ...materializedPayload } = normalized.materializedPayload;
    const content: ConvergentBaselineContentV2 = {
      materializedPayload,
      state: normalized.state,
    };
    const contentHash = await computeBaselineContentHash(content);
    if (contentHash) {
      const contentKey = convergentBaselineContentKey(contentHash);
      const meta: ConvergentBaselineMetaV2 = {
        contentHash,
        schemaVersion: 2,
        provider: normalized.provider,
        remoteVersion: normalized.remoteVersion,
        remoteUpdatedAt: normalized.remoteUpdatedAt,
        remoteDeviceId: normalized.remoteDeviceId,
        syncedAt,
      };
      const encryptedMeta = await encryptLocalStorageValue(meta, encryptionKey);
      const pointerValue = JSON.stringify({
        __netcattyContentRef: 1,
        contentHash,
        meta: encryptedMeta,
      } satisfies ConvergentBaselineRefEnvelope);

      const batch: { key: string; value: string; ifAbsent?: boolean }[] = [];
      if (identity) {
        batch.push({
          key: convergentProviderBaselineIdentityKey(baseline.provider),
          value: identity,
        });
      }
      // Refresh ciphertext with the current key and publish it atomically with
      // the pointer. A prior read cannot establish existence across concurrent GC.
      batch.push({
        key: contentKey,
        value: await encryptLocalStorageValue(content, encryptionKey),
      });
      batch.push({ key: storageKey, value: pointerValue });

      // Commit identity, shared content blob, and provider
      // pointer atomically in one IDB transaction so concurrent GC can never
      // observe an unreferenced content blob.
      await idbPutSyncBlobsAtomic(batch, () => {
        this.assertSyncSecurityGeneration?.(generation);
        if (activeRotations || this.state.unlockedKey?.derivedKey !== encryptionKey ||
            JSON.stringify(this.loadFromStorage(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG)) !== previousConfig) {
          throw new Error('Master key changed while saving a shared baseline');
        }
      });
      // A downgraded client may have written a newer localStorage baseline.
      // Let readConvergentRecordWithMerge compare versions before cleanup.
      await pruneUnreferencedConvergentBaselineContents([contentKey]);
      return;
    }

    if (identity) {
      await idbPutSyncBlob(
        convergentProviderBaselineIdentityKey(baseline.provider),
        identity,
        { errorLabel: `convergent baseline identity for ${baseline.provider}` },
      );
    }
  }
  await saveEncryptedConvergentRecord(
    this,
    storageKey,
    await encryptLocalStorageValue(normalized, encryptionKey),
    {
      idbLabel: `convergent baseline for ${baseline.provider}`,
      localErrorMessage: `Unable to persist convergent baseline for ${baseline.provider}`,
    },
  );
}

export async function loadConvergentProviderBaselineImpl(
  this: any,
  provider: CloudProvider,
): Promise<ConvergentProviderBaselineV2 | null> {
  const identityKey = convergentProviderBaselineIdentityKey(provider);
  const storageKey = this.convergentProviderBaselineKey(provider);
  return readConvergentRecordWithMerge<ConvergentProviderBaselineV2>(this, {
    storageKey,
    decode: decodeConvergentBaseline(provider),
    resolveLinkedKey: (value) => {
      const ref = parseConvergentBaselineRefEnvelope(value);
      return ref ? convergentBaselineContentKey(ref.contentHash) : null;
    },
    isLegacyNewer: (candidate, current) => {
      const candidateVersion = Number.isFinite(candidate.remoteVersion) ? candidate.remoteVersion : -1;
      const currentVersion = Number.isFinite(current.remoteVersion) ? current.remoteVersion : -1;
      if (candidateVersion !== currentVersion) {
        return candidateVersion > currentVersion;
      }
      return candidate.remoteUpdatedAt > current.remoteUpdatedAt;
    },
    invalidLegacyMessage: `Convergent baseline for ${provider} is invalid`,
    keepLegacyCopy: false,
    validateIdbValue: async () => {
      const currentIdentity = await providerIdentityHash(this, provider);
      if (currentIdentity === null) return true;
      let storedIdentity: string | null = null;
      try {
        storedIdentity = await idbGetSyncBlob(identityKey);
      } catch (error) {
        console.warn(
          `[CloudSyncManager] Failed to read convergent baseline identity for ${provider}`,
          error,
        );
        return false;
      }
      if (storedIdentity === currentIdentity) return true;
      // The connection changed while a released client could only reach
      // localStorage. Drop the previous target's baseline instead of reusing
      // its data with the new bucket/account.
      try {
        await idbDeleteSyncBlobs([storageKey, identityKey]);
        await pruneUnreferencedConvergentBaselineContents();
      } catch (deleteError) {
        console.warn(
          `[CloudSyncManager] Failed to drop stale convergent baseline for ${provider}`,
          deleteError,
        );
      }
      return false;
    },
    beforePersistLegacy: async () => {
      const identity = await providerIdentityHash(this, provider);
      if (identity) {
        await idbPutSyncBlob(identityKey, identity, {
          errorLabel: `convergent baseline identity for ${provider}`,
        });
      }
    },
  });
}

function convergentProviders(manager: any): CloudProvider[] {
  const providers = new Set<CloudProvider>(listedProviders(manager));
  if (typeof manager?.listRegisteredPluginProviderIds === 'function') {
    for (const id of manager.listRegisteredPluginProviderIds()) {
      providers.add(id as CloudProvider);
    }
  }
  return [...providers];
}

function convergentStorageKeys(manager: any): string[] {
  const keys = new Set<string>([SYNC_STORAGE_KEYS.CONVERGENT_REPLICA]);
  for (const provider of convergentProviders(manager)) {
    keys.add(manager.convergentProviderBaselineKey(provider));
  }
  return [...keys];
}

function convergentIdbStorageKeys(manager: any): string[] {
  const keys = new Set<string>(convergentStorageKeys(manager));
  for (const provider of convergentProviders(manager)) {
    keys.add(convergentProviderBaselineIdentityKey(provider));
  }
  return [...keys];
}

export async function clearConvergentSyncStorageImpl(
  this: any,
  confirmed: boolean,
): Promise<void> {
  if (!confirmed) throw new Error('Explicit confirmation is required to remove convergent sync state');
  const localKeys = convergentStorageKeys(this);
  for (const key of localKeys) {
    this.removeFromStorage(key);
  }
  // A confirmed downgrade must not report success while trusted v2 state can
  // still be read back, so surface IndexedDB deletion failures to the caller.
  if (isSyncBlobIdbAvailable()) {
    const contentKeys = await idbListSyncBlobKeysByPrefix(CONVERGENT_BASELINE_CONTENT_KEY_PREFIX);
    await idbDeleteSyncBlobs([...convergentIdbStorageKeys(this), ...contentKeys]);
  }
}

function idbBackedSyncStorageKeys(manager: any): string[] {
  const keys = new Set<string>([
    manager.syncBaseKey(),
    SYNC_STORAGE_KEYS.CONVERGENT_REPLICA,
  ]);
  if (typeof manager.syncSnapshotsKey === 'function') {
    keys.add(manager.syncSnapshotsKey());
  }
  const providers = new Set<CloudProvider>(listedProviders(manager));
  if (typeof manager?.listRegisteredPluginProviderIds === 'function') {
    for (const id of manager.listRegisteredPluginProviderIds()) {
      providers.add(id as CloudProvider);
    }
  }
  for (const provider of providers) {
    keys.add(manager.syncBaseKey(provider));
    if (typeof manager.convergentProviderBaselineKey === 'function') {
      keys.add(manager.convergentProviderBaselineKey(provider));
    }
    if (typeof manager.syncSnapshotsKey === 'function') {
      keys.add(manager.syncSnapshotsKey(provider));
    }
  }
  return [...keys];
}

/**
 * Re-encrypt every derived-key local record before committing the new master
 * configuration. Values are prepared first, concurrent changes abort the
 * transaction, and any write failure rolls all keys back to their exact prior
 * ciphertext.
 */
export async function reencryptSyncStorageImpl(
  this: any,
  oldKey: CryptoKey,
  newKey: CryptoKey,
  newConfig: MasterKeyConfig,
): Promise<void> {
  activeRotations += 1;
  try {
    await withBaselineKeyLock('exclusive', () => rotateSyncStorage.call(this, oldKey, newKey, newConfig));
  } finally {
    activeRotations -= 1;
  }
}

async function rotateSyncStorage(
  this: any,
  oldKey: CryptoKey,
  newKey: CryptoKey,
  newConfig: MasterKeyConfig,
): Promise<void> {
  const idbBlobKeys = idbBackedSyncStorageKeys(this);
  const legacyBases = new Set(convergentProviders(this).map(provider => this.syncBaseKey(provider)));
  const idbAvailable = isSyncBlobIdbAvailable();
  const previousConfig = (
    this.loadFromStorage(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG)
    ?? this.state.masterKeyConfig
  ) as MasterKeyConfig | null;
  const localOriginals = new Map<string, unknown>();
  const localReplacements = new Map<string, string>();
  const idbOriginals = new Map<string, string | null>();
  const idbReplacements = new Map<string, string>();
  const legacyKeysToRemove: string[] = [];
  let bestEffortReplicaMirror: string | null = null;

  const baselineProviderByKey = new Map<string, CloudProvider>();
  if (typeof this.convergentProviderBaselineKey === 'function') {
    for (const provider of convergentProviders(this)) {
      baselineProviderByKey.set(this.convergentProviderBaselineKey(provider), provider);
    }
  }

  for (const key of idbBlobKeys) {
    const rotateValue = (value: unknown, encoded: string) => encryptLocalStorageValue(
      legacyBases.has(key) ? withBaseIdentity(value, syncBaseWriteTag(encoded)) : value,
      newKey,
    );
    const legacyEncoded = this.loadFromStorage(key) as unknown;
    const idbEncoded = idbAvailable ? await idbGetSyncBlob(key) : null;
    localOriginals.set(key, legacyEncoded ?? null);
    if (idbAvailable) {
      idbOriginals.set(key, idbEncoded);
    }

    const stampBaselineIdentityForMigration = async (): Promise<void> => {
      const baselineProvider = baselineProviderByKey.get(key);
      if (!baselineProvider) return;
      // Stamp the connection identity alongside baselines migrated during
      // key rotation so the next load trusts them instead of dropping them
      // as an unverified connection mismatch.
      const identity = await providerIdentityHash(this, baselineProvider);
      if (!identity) return;
      const identityKey = convergentProviderBaselineIdentityKey(baselineProvider);
      idbOriginals.set(identityKey, await idbGetSyncBlob(identityKey));
      idbReplacements.set(identityKey, identity);
    };

    if (idbEncoded !== null) {
      const refEnvelope = parseConvergentBaselineRefEnvelope(idbEncoded);
      if (refEnvelope) {
        const contentKey = convergentBaselineContentKey(refEnvelope.contentHash);
        let reencryptedMeta: string;
        let contentEncoded: string | null = null;
        let reencryptedContent: string | null = null;
        try {
          const decodedMeta = await decryptLocalStorageValue<ConvergentBaselineMetaV2>(refEnvelope.meta, oldKey);
          reencryptedMeta = await encryptLocalStorageValue(decodedMeta, newKey);
          if (!idbOriginals.has(contentKey)) {
            contentEncoded = await idbGetSyncBlob(contentKey);
            if (contentEncoded === null) {
              throw new Error(`Missing shared convergent baseline content blob: ${contentKey}`);
            }
            const decodedContent = await decryptLocalStorageValue<unknown>(contentEncoded, oldKey);
            reencryptedContent = await encryptLocalStorageValue(decodedContent, newKey);
          }
        } catch (error) {
          if (typeof legacyEncoded !== 'string') throw error;
          const legacyValue = await decryptLocalStorageValue<unknown>(legacyEncoded, oldKey);
          idbReplacements.set(key, await encryptLocalStorageValue(legacyValue, newKey));
          await stampBaselineIdentityForMigration();
          legacyKeysToRemove.push(key);
          continue;
        }
        idbReplacements.set(
          key,
          JSON.stringify({
            __netcattyContentRef: 1,
            contentHash: refEnvelope.contentHash,
            meta: reencryptedMeta,
          } satisfies ConvergentBaselineRefEnvelope),
        );
        if (contentEncoded !== null && reencryptedContent !== null) {
          idbOriginals.set(contentKey, contentEncoded);
          idbReplacements.set(contentKey, reencryptedContent);
        }
        if (typeof legacyEncoded === 'string') {
          try {
            const legacyValue = await decryptLocalStorageValue<unknown>(legacyEncoded, oldKey);
            localReplacements.set(key, await encryptLocalStorageValue(legacyValue, newKey));
          } catch {
            legacyKeysToRemove.push(key);
          }
        }
        continue;
      }

      let idbDecoded: { value: unknown } | null = null;
      let idbError: unknown = null;
      try {
        idbDecoded = { value: await decryptLocalStorageValue<unknown>(idbEncoded, oldKey) };
      } catch (error) {
        idbError = error;
      }

      if (idbDecoded !== null) {
        const reencryptedIdb = await rotateValue(idbDecoded.value, idbEncoded);
        idbReplacements.set(key, reencryptedIdb);
        if (typeof legacyEncoded === 'string') {
          try {
            // Keep any readable legacy copy re-encrypted as well. An older
            // client may have written a newer record there; the next load
            // compares freshness and reclaims it only when it is stale.
            const legacyValue = await decryptLocalStorageValue<unknown>(legacyEncoded, oldKey);
            localReplacements.set(key, await rotateValue(legacyValue, legacyEncoded));
          } catch {
            // Unreadable legacy copy (e.g., encrypted with an obsolete key)
            // cannot be merged on load. Drop it after commit and best-effort
            // refresh the replica mirror from the valid IDB record.
            legacyKeysToRemove.push(key);
            if (key === SYNC_STORAGE_KEYS.CONVERGENT_REPLICA) {
              bestEffortReplicaMirror = reencryptedIdb;
            }
          }
        }
        continue;
      }

      // IndexedDB ciphertext failed to decrypt with oldKey (for example after
      // upgrading, rolling back and rotating password on an older client, then
      // upgrading again). Recover a readable current-key legacy record if one
      // exists instead of failing the password change.
      if (typeof legacyEncoded !== 'string') {
        throw idbError;
      }
      const legacyValue = await decryptLocalStorageValue<unknown>(legacyEncoded, oldKey);
      const reencryptedLegacy = await rotateValue(legacyValue, legacyEncoded);
      idbReplacements.set(key, reencryptedLegacy);
      await stampBaselineIdentityForMigration();
      if (key === SYNC_STORAGE_KEYS.CONVERGENT_REPLICA) {
        localReplacements.set(key, reencryptedLegacy);
      } else {
        legacyKeysToRemove.push(key);
      }
      continue;
    }

    if (legacyEncoded == null) continue;
    if (typeof legacyEncoded !== 'string') throw new Error(`Encrypted sync record ${key} is invalid`);
    const value = await decryptLocalStorageValue<unknown>(legacyEncoded, oldKey);
    const reencrypted = await rotateValue(value, legacyEncoded);
    if (idbAvailable) {
      idbReplacements.set(key, reencrypted);
      await stampBaselineIdentityForMigration();
      if (key === SYNC_STORAGE_KEYS.CONVERGENT_REPLICA) {
        // Keep the localStorage replica mirror during migration so older
        // clients rolling back before another sync can still read it.
        localReplacements.set(key, reencrypted);
      } else {
        legacyKeysToRemove.push(key);
      }
    } else {
      localReplacements.set(key, reencrypted);
    }
  }

  for (const [key, original] of localOriginals) {
    const current = this.loadFromStorage(key) as unknown;
    if ((current ?? null) !== original) {
      throw new Error('Sync data changed while the master key was being rotated');
    }
  }
  if (idbAvailable) {
    for (const [key, original] of idbOriginals) {
      const current = await idbGetSyncBlob(key);
      if ((current ?? null) !== original) {
        throw new Error('Sync data changed while the master key was being rotated');
      }
    }
  }

  const currentConfig = this.loadFromStorage(
    SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG,
  ) as MasterKeyConfig | null;
  if (JSON.stringify(currentConfig) !== JSON.stringify(previousConfig)) {
    throw new Error('Master key configuration changed while it was being rotated');
  }

  const committedLocal: string[] = [];
  const rotation = Array.from(idbReplacements, ([key, value]) => ({
    key, value, expected: idbOriginals.get(key) ?? null,
  }));
  let idbCommitted = false;
  try {
    for (const [key, replacement] of localReplacements) {
      if (this.saveToStorage(key, replacement) === false) {
        throw new Error(`Unable to persist re-encrypted sync record: ${key}`);
      }
      committedLocal.push(key);
    }
    if (rotation.length) {
      // A peer may clear local data after the preflight. Compare and publish
      // all references and content together, without resurrecting a cleared record.
      await commitSyncBaseline(rotation, () => undefined);
      idbCommitted = true;
    }
    if (this.saveToStorage(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG, newConfig) === false) {
      throw new Error('Unable to persist the new master key configuration');
    }
  } catch (error) {
    if (idbCommitted) {
      try {
        await commitSyncBaseline(rotation.map(({ key, value, expected }) => ({
          key, expected: value, value: expected,
        })), () => undefined, 'rollback');
      } catch (rollbackError) {
        console.warn('[CloudSyncManager] Failed to roll back IndexedDB sync records', rollbackError);
      }
    }
    for (const key of committedLocal.reverse()) {
      const original = localOriginals.get(key);
      if (original !== undefined && original !== null) this.saveToStorage(key, original);
    }
    if (previousConfig) this.saveToStorage(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG, previousConfig);
    else this.removeFromStorage(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG);
    throw error;
  }

  if (legacyKeysToRemove.length) await pruneUnreferencedConvergentBaselineContents();
  for (const key of legacyKeysToRemove) {
    try {
      this.removeFromStorage(key);
    } catch (removeError) {
      console.warn(`[CloudSyncManager] Failed to remove migrated legacy sync record ${key}`, removeError);
    }
  }
  if (bestEffortReplicaMirror !== null) {
    writeLegacyCopy(this, SYNC_STORAGE_KEYS.CONVERGENT_REPLICA, bestEffortReplicaMirror);
  }
}
