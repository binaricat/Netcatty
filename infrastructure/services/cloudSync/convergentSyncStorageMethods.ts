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
  idbDeleteSyncBlobs,
  idbGetSyncBlob,
  idbPutSyncBlob,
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
  if (this.saveToStorage(
    SYNC_STORAGE_KEYS.CONVERGENT_REPLICA,
    await encryptLocalStorageValue(normalized, requireLocalEncryptionKey(this)),
  ) === false) throw new Error('Unable to persist convergent sync replica');
}

export async function loadConvergentReplicaImpl(this: any): Promise<ConvergentReplicaRecordV2 | null> {
  const encoded = this.loadFromStorage(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA) as unknown;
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
  if (this.saveToStorage(
    this.convergentProviderBaselineKey(baseline.provider),
    await encryptLocalStorageValue(normalized, requireLocalEncryptionKey(this)),
  ) === false) throw new Error(`Unable to persist convergent baseline for ${baseline.provider}`);
}

export async function loadConvergentProviderBaselineImpl(
  this: any,
  provider: CloudProvider,
): Promise<ConvergentProviderBaselineV2 | null> {
  const encoded = this.loadFromStorage(this.convergentProviderBaselineKey(provider)) as unknown;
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

export function clearConvergentSyncStorageImpl(this: any, confirmed: boolean): void {
  if (!confirmed) throw new Error('Explicit confirmation is required to remove convergent sync state');
  this.removeFromStorage(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA);
  for (const provider of listedProviders(this)) {
    this.removeFromStorage(this.convergentProviderBaselineKey(provider));
  }
}

function syncBlobStorageKeys(manager: any): string[] {
  const keys = new Set<string>([manager.syncBaseKey()]);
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
    if (typeof manager.syncSnapshotsKey === 'function') {
      keys.add(manager.syncSnapshotsKey(provider));
    }
  }
  return [...keys];
}

function localOnlyEncryptedSyncKeys(manager: any): string[] {
  const keys = new Set<string>([SYNC_STORAGE_KEYS.CONVERGENT_REPLICA]);
  for (const provider of listedProviders(manager)) {
    keys.add(manager.convergentProviderBaselineKey(provider));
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
  const localOnlyKeys = localOnlyEncryptedSyncKeys(this);
  const idbBlobKeys = syncBlobStorageKeys(this);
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

  for (const key of localOnlyKeys) {
    const encoded = this.loadFromStorage(key) as unknown;
    if (encoded == null) {
      localOriginals.set(key, null);
      continue;
    }
    if (typeof encoded !== 'string') throw new Error(`Encrypted sync record ${key} is invalid`);
    localOriginals.set(key, encoded);
    const value = await decryptLocalStorageValue<unknown>(encoded, oldKey);
    localReplacements.set(key, await encryptLocalStorageValue(value, newKey));
  }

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
