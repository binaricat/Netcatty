/* eslint-disable @typescript-eslint/no-explicit-any */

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
  idbPutSyncBlob,
  idbPutSyncBlobIfAbsent,
  isSyncBlobIdbAvailable,
} from './syncBlobIdbStorage';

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

type DecodeConvergentRecord<T> = (encoded: string, key: CryptoKey) => Promise<T>;

interface ConvergentRecordMergeOptions<T> {
  storageKey: string;
  decode: DecodeConvergentRecord<T>;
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
    let idbReadable = false;
    if (idbAvailable) {
      try {
        idbEncoded = await idbGetSyncBlob(storageKey);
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
        idbValue = await decode(idbEncoded, encryptionKey);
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
      const idbEncoded = await idbGetSyncBlob(storageKey);
      if (idbEncoded !== null) idbValue = await decode(idbEncoded, encryptionKey);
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
  return async (encoded, key) => {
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

export async function saveConvergentProviderBaselineImpl(
  this: any,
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
  if (isSyncBlobIdbAvailable()) {
    const identity = await providerIdentityHash(this, baseline.provider, options?.resourceId);
    if (identity) {
      // Stamp the connection before the baseline so a later bucket/account
      // change can invalidate this trust anchor even if the released client
      // changed it and could only clear localStorage.
      await idbPutSyncBlob(
        convergentProviderBaselineIdentityKey(baseline.provider),
        identity,
        { errorLabel: `convergent baseline identity for ${baseline.provider}` },
      );
    }
  }
  await saveEncryptedConvergentRecord(
    this,
    this.convergentProviderBaselineKey(baseline.provider),
    await encryptLocalStorageValue(normalized, requireLocalEncryptionKey(this)),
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
    await idbDeleteSyncBlobs(convergentIdbStorageKeys(this));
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
  const idbBlobKeys = idbBackedSyncStorageKeys(this);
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
      let idbDecoded: { value: unknown } | null = null;
      let idbError: unknown = null;
      try {
        idbDecoded = { value: await decryptLocalStorageValue<unknown>(idbEncoded, oldKey) };
      } catch (error) {
        idbError = error;
      }

      if (idbDecoded !== null) {
        const reencryptedIdb = await encryptLocalStorageValue(idbDecoded.value, newKey);
        idbReplacements.set(key, reencryptedIdb);
        if (typeof legacyEncoded === 'string') {
          try {
            // Keep any readable legacy copy re-encrypted as well. An older
            // client may have written a newer record there; the next load
            // compares freshness and reclaims it only when it is stale.
            const legacyValue = await decryptLocalStorageValue<unknown>(legacyEncoded, oldKey);
            localReplacements.set(key, await encryptLocalStorageValue(legacyValue, newKey));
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
      const reencryptedLegacy = await encryptLocalStorageValue(legacyValue, newKey);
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
    const reencrypted = await encryptLocalStorageValue(value, newKey);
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
  const committedIdb: string[] = [];
  try {
    for (const [key, replacement] of localReplacements) {
      if (this.saveToStorage(key, replacement) === false) {
        throw new Error(`Unable to persist re-encrypted sync record: ${key}`);
      }
      committedLocal.push(key);
    }
    for (const [key, replacement] of idbReplacements) {
      await idbPutSyncBlob(key, replacement, {
        errorLabel: `re-encrypted sync record (${key})`,
      });
      committedIdb.push(key);
    }
    if (this.saveToStorage(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG, newConfig) === false) {
      throw new Error('Unable to persist the new master key configuration');
    }
  } catch (error) {
    for (const key of committedIdb.reverse()) {
      const original = idbOriginals.get(key) ?? null;
      try {
        if (original !== null) {
          await idbPutSyncBlob(key, original);
        } else {
          await idbDeleteSyncBlobs([key]);
        }
      } catch (rollbackError) {
        console.warn(`[CloudSyncManager] Failed to roll back IndexedDB sync record ${key}`, rollbackError);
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
