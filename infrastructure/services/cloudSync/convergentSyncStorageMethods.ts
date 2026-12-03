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
  deleteSyncBlobsFromIdb,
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
 * Convergent state outgrows the Chromium DOM Storage quota once AI chat
 * history is synced, so the encrypted replica and provider baselines live in
 * IndexedDB when it is available (#4661). Legacy localStorage copies are
 * migrated on read and removed on write.
 */
async function saveEncryptedConvergentRecord(
  manager: any,
  storageKey: string,
  encrypted: string,
  options: { idbLabel: string; localErrorMessage: string },
): Promise<void> {
  if (isSyncBlobIdbAvailable()) {
    await idbPutSyncBlob(storageKey, encrypted, { errorLabel: options.idbLabel });
    try {
      manager.removeFromStorage?.(storageKey);
    } catch (removeError) {
      console.warn(
        `[CloudSyncManager] Failed to remove legacy convergent sync key ${storageKey}`,
        removeError,
      );
    }
    return;
  }
  if (manager.saveToStorage(storageKey, encrypted) === false) {
    throw new Error(options.localErrorMessage);
  }
}

async function loadEncryptedConvergentRecord(
  manager: any,
  storageKey: string,
): Promise<unknown> {
  let idbEncoded: string | null = null;
  let idbReadable = false;
  if (isSyncBlobIdbAvailable()) {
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
  if (idbEncoded !== null) return idbEncoded;

  const legacyEncoded = manager.loadFromStorage(storageKey) as unknown;
  if (typeof legacyEncoded !== 'string' || !idbReadable) {
    return legacyEncoded ?? null;
  }

  try {
    await idbPutSyncBlobIfAbsent(storageKey, legacyEncoded);
    try {
      manager.removeFromStorage?.(storageKey);
    } catch (removeError) {
      console.warn(
        `[CloudSyncManager] Failed to remove migrated legacy convergent sync key ${storageKey}`,
        removeError,
      );
    }
  } catch (migrateError) {
    console.warn(
      `[CloudSyncManager] Failed to migrate ${storageKey} to IndexedDB; keeping legacy localStorage copy`,
      migrateError,
    );
  }
  return legacyEncoded;
}

export async function saveConvergentReplicaImpl(
  this: any,
  record: ConvergentReplicaRecordV2,
): Promise<void> {
  if (record.schemaVersion !== 2) throw new Error('Unsupported convergent replica schema');
  assertValidConvergentSyncState(record.state);
  const normalized: ConvergentReplicaRecordV2 = {
    schemaVersion: 2,
    state: canonicalizeConvergentSyncState(record.state),
    updatedAt: record.updatedAt,
  };
  await saveEncryptedConvergentRecord(
    this,
    SYNC_STORAGE_KEYS.CONVERGENT_REPLICA,
    await encryptLocalStorageValue(normalized, requireLocalEncryptionKey(this)),
    {
      idbLabel: 'convergent sync replica',
      localErrorMessage: 'Unable to persist convergent sync replica',
    },
  );
}

export async function loadConvergentReplicaImpl(this: any): Promise<ConvergentReplicaRecordV2 | null> {
  const encoded = await loadEncryptedConvergentRecord(
    this,
    SYNC_STORAGE_KEYS.CONVERGENT_REPLICA,
  );
  if (!encoded) return null;
  if (typeof encoded !== 'string') throw new Error('Convergent replica record is invalid');
  const record = await decryptLocalStorageValue<ConvergentReplicaRecordV2>(
    encoded,
    requireLocalEncryptionKey(this),
  );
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

export async function saveConvergentProviderBaselineImpl(
  this: any,
  baseline: ConvergentProviderBaselineV2,
): Promise<void> {
  if (baseline.schemaVersion !== 2) throw new Error('Unsupported convergent baseline schema');
  assertValidConvergentSyncState(baseline.state);
  const normalized: ConvergentProviderBaselineV2 = {
    ...baseline,
    materializedPayload: stripConvergentSyncEnvelope(baseline.materializedPayload),
    state: canonicalizeConvergentSyncState(baseline.state),
  };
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
  const encoded = await loadEncryptedConvergentRecord(
    this,
    this.convergentProviderBaselineKey(provider),
  );
  if (!encoded) return null;
  if (typeof encoded !== 'string') throw new Error(`Convergent baseline for ${provider} is invalid`);
  const baseline = await decryptLocalStorageValue<ConvergentProviderBaselineV2>(
    encoded,
    requireLocalEncryptionKey(this),
  );
  if (baseline?.schemaVersion !== 2 || baseline.provider !== provider) {
    throw new Error(`Convergent baseline for ${provider} has an unsupported schema`);
  }
  assertValidConvergentSyncState(baseline.state);
  return {
    ...baseline,
    materializedPayload: stripConvergentSyncEnvelope(baseline.materializedPayload),
    state: canonicalizeConvergentSyncState(baseline.state),
  };
}

function convergentStorageKeys(manager: any): string[] {
  const keys = new Set<string>([SYNC_STORAGE_KEYS.CONVERGENT_REPLICA]);
  const providers = new Set<CloudProvider>(listedProviders(manager));
  if (typeof manager?.listRegisteredPluginProviderIds === 'function') {
    for (const id of manager.listRegisteredPluginProviderIds()) {
      providers.add(id as CloudProvider);
    }
  }
  for (const provider of providers) {
    keys.add(manager.convergentProviderBaselineKey(provider));
  }
  return [...keys];
}

export async function clearConvergentSyncStorageImpl(
  this: any,
  confirmed: boolean,
): Promise<void> {
  if (!confirmed) throw new Error('Explicit confirmation is required to remove convergent sync state');
  const keys = convergentStorageKeys(this);
  for (const key of keys) {
    this.removeFromStorage(key);
  }
  await deleteSyncBlobsFromIdb(keys);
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

  for (const key of idbBlobKeys) {
    const legacyEncoded = this.loadFromStorage(key) as unknown;
    const idbEncoded = idbAvailable ? await idbGetSyncBlob(key) : null;
    localOriginals.set(key, legacyEncoded ?? null);
    if (idbAvailable) {
      idbOriginals.set(key, idbEncoded);
    }

    if (idbEncoded !== null) {
      const value = await decryptLocalStorageValue<unknown>(idbEncoded, oldKey);
      idbReplacements.set(key, await encryptLocalStorageValue(value, newKey));
      if (legacyEncoded != null) {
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
      legacyKeysToRemove.push(key);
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
}
