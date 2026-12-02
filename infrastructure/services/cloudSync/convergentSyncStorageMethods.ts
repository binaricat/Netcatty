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
  encryptSyncRecordBytes,
} from './encryptedLocalStorage';
import {
  idbDeleteSyncRecord,
  idbDeleteSyncRecords,
  idbGetSyncRecord,
  idbPutSyncRecord,
  idbPutSyncRecordIfAbsent,
  isConvergentSyncIdbAvailable,
} from './convergentSyncIdbStorage';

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

function isEncryptedSyncRecordValue(value: unknown): value is string | Uint8Array {
  return typeof value === 'string' || value instanceof Uint8Array;
}

function encryptedRecordsEqual(
  a: string | Uint8Array | null,
  b: string | Uint8Array | null,
): boolean {
  if (a === b) return true;
  if (a instanceof Uint8Array && b instanceof Uint8Array) {
    if (a.byteLength !== b.byteLength) return false;
    for (let i = 0; i < a.byteLength; i += 1) {
      if (a[i] !== b[i]) return false;
    }
    return true;
  }
  return false;
}

async function writeLargeSyncRecord(
  manager: any,
  key: string,
  value: unknown,
  encryptionKey: CryptoKey,
  errorMessage: string,
): Promise<void> {
  if (isConvergentSyncIdbAvailable()) {
    try {
      const bytes = await encryptSyncRecordBytes(value, encryptionKey);
      await idbPutSyncRecord(key, bytes);
      // Free legacy localStorage slot now that IndexedDB holds the record.
      if (typeof manager.removeFromStorage === 'function') {
        manager.removeFromStorage(key);
      }
      return;
    } catch (idbWriteError) {
      // Preserve any existing durable IndexedDB record until the localStorage
      // fallback write has actually succeeded.
      const previousLegacy = typeof manager.loadFromStorage === 'function'
        ? manager.loadFromStorage(key)
        : null;
      const encoded = await encryptLocalStorageValue(value, encryptionKey);
      if (manager.saveToStorage(key, encoded) === false) {
        throw new Error(`${errorMessage} (local storage quota exceeded)`);
      }

      // Now clear any stale IndexedDB copy so subsequent reads cannot silently
      // prefer an older IDB record over the newly written fallback copy.
      let idbClearedOrUnreachable = false;
      try {
        await idbDeleteSyncRecord(key);
        idbClearedOrUnreachable = true;
      } catch {
        try {
          const existing = await idbGetSyncRecord(key);
          idbClearedOrUnreachable = existing == null;
        } catch {
          // IndexedDB is completely unreachable (e.g. open failure); reads will
          // also miss IDB and load localStorage, so fallback is authoritative.
          idbClearedOrUnreachable = true;
        }
      }
      if (!idbClearedOrUnreachable) {
        if (previousLegacy == null) {
          if (typeof manager.removeFromStorage === 'function') manager.removeFromStorage(key);
        } else {
          manager.saveToStorage(key, previousLegacy);
        }
        throw new Error(
          `${errorMessage} (IndexedDB write failed and stale record could not be cleared: ${
            idbWriteError instanceof Error ? idbWriteError.message : String(idbWriteError)
          })`,
        );
      }
      return;
    }
  }
  const encoded = await encryptLocalStorageValue(value, encryptionKey);
  if (manager.saveToStorage(key, encoded) === false) {
    throw new Error(`${errorMessage} (local storage quota exceeded)`);
  }
}

async function readLargeSyncRecord<T>(
  manager: any,
  key: string,
  encryptionKey: CryptoKey,
  invalidMessage: string,
): Promise<T | null> {
  if (isConvergentSyncIdbAvailable()) {
    let idbValue: Uint8Array | string | null = null;
    try {
      idbValue = await idbGetSyncRecord(key);
    } catch {
      idbValue = null;
    }
    if (idbValue != null) {
      return await decryptLocalStorageValue<T>(idbValue, encryptionKey);
    }
  }

  const legacyEncoded = manager.loadFromStorage(key) as unknown;
  if (!legacyEncoded) return null;
  if (!isEncryptedSyncRecordValue(legacyEncoded)) {
    throw new Error(invalidMessage);
  }
  const decoded = await decryptLocalStorageValue<T>(legacyEncoded, encryptionKey);

  // Best-effort transparent migration from legacy localStorage to IndexedDB
  // to reclaim localStorage quota on the first successful read. Uses atomic
  // insert-if-absent so a concurrent sync write to IndexedDB is never clobbered.
  if (isConvergentSyncIdbAvailable()) {
    try {
      const bytes = await encryptSyncRecordBytes(decoded, encryptionKey);
      await idbPutSyncRecordIfAbsent(key, bytes);
      if (typeof manager.removeFromStorage === 'function') {
        manager.removeFromStorage(key);
      }
    } catch {
      // Keep legacy localStorage record intact if migration write fails.
    }
  }

  return decoded;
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
  await writeLargeSyncRecord(
    this,
    SYNC_STORAGE_KEYS.CONVERGENT_REPLICA,
    normalized,
    requireLocalEncryptionKey(this),
    'Unable to persist convergent sync replica',
  );
}

export async function loadConvergentReplicaImpl(this: any): Promise<ConvergentReplicaRecordV2 | null> {
  const record = await readLargeSyncRecord<ConvergentReplicaRecordV2>(
    this,
    SYNC_STORAGE_KEYS.CONVERGENT_REPLICA,
    requireLocalEncryptionKey(this),
    'Convergent replica record is invalid',
  );
  if (!record) return null;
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
  await writeLargeSyncRecord(
    this,
    this.convergentProviderBaselineKey(baseline.provider),
    normalized,
    requireLocalEncryptionKey(this),
    `Unable to persist convergent baseline for ${baseline.provider}`,
  );
}

export async function loadConvergentProviderBaselineImpl(
  this: any,
  provider: CloudProvider,
): Promise<ConvergentProviderBaselineV2 | null> {
  const baseline = await readLargeSyncRecord<ConvergentProviderBaselineV2>(
    this,
    this.convergentProviderBaselineKey(provider),
    requireLocalEncryptionKey(this),
    `Convergent baseline for ${provider} is invalid`,
  );
  if (!baseline) return null;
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
  const keys = [
    SYNC_STORAGE_KEYS.CONVERGENT_REPLICA,
    ...listedProviders(this).map((provider) => this.convergentProviderBaselineKey(provider)),
  ];
  for (const key of keys) {
    this.removeFromStorage(key);
  }
  if (isConvergentSyncIdbAvailable()) {
    void idbDeleteSyncRecords(keys).catch(() => {});
  }
}

function encryptedSyncStorageKeys(manager: any): string[] {
  const keys = new Set<string>([
    manager.syncBaseKey(),
    manager.syncSnapshotsKey(),
    SYNC_STORAGE_KEYS.CONVERGENT_REPLICA,
  ]);
  for (const provider of listedProviders(manager)) {
    keys.add(manager.syncBaseKey(provider));
    keys.add(manager.syncSnapshotsKey(provider));
    keys.add(manager.convergentProviderBaselineKey(provider));
  }
  return [...keys];
}

function largeIdbSyncKeys(manager: any): Set<string> {
  const keys = new Set<string>([SYNC_STORAGE_KEYS.CONVERGENT_REPLICA]);
  for (const provider of listedProviders(manager)) {
    keys.add(manager.convergentProviderBaselineKey(provider));
  }
  return keys;
}

/**
 * Re-encrypt every derived-key local record (both localStorage and IndexedDB)
 * before committing the new master configuration. Values are prepared first,
 * concurrent changes abort the transaction, and any write failure rolls all
 * keys back to their exact prior ciphertext.
 */
export async function reencryptSyncStorageImpl(
  this: any,
  oldKey: CryptoKey,
  newKey: CryptoKey,
  newConfig: MasterKeyConfig,
): Promise<void> {
  const keys = encryptedSyncStorageKeys(this);
  const idbKeys = largeIdbSyncKeys(this);
  const useIdb = isConvergentSyncIdbAvailable();
  const previousConfig = (
    this.loadFromStorage(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG)
    ?? this.state.masterKeyConfig
  ) as MasterKeyConfig | null;

  const originals = new Map<string, string | null>();
  const replacements = new Map<string, string>();
  const idbOriginals = new Map<string, Uint8Array | string | null>();
  const idbReplacements = new Map<string, Uint8Array>();

  for (const key of keys) {
    const encoded = this.loadFromStorage(key) as unknown;
    if (encoded == null) {
      originals.set(key, null);
    } else {
      if (typeof encoded !== 'string') throw new Error(`Encrypted sync record ${key} is invalid`);
      originals.set(key, encoded);
      const value = await decryptLocalStorageValue<unknown>(encoded, oldKey);
      replacements.set(key, await encryptLocalStorageValue(value, newKey));
    }

    if (useIdb && idbKeys.has(key)) {
      const idbEncoded = await idbGetSyncRecord(key);
      if (idbEncoded == null) {
        idbOriginals.set(key, null);
      } else {
        idbOriginals.set(key, idbEncoded);
        const value = await decryptLocalStorageValue<unknown>(idbEncoded, oldKey);
        idbReplacements.set(key, await encryptSyncRecordBytes(value, newKey));
      }
    }
  }

  for (const [key, original] of originals) {
    const current = this.loadFromStorage(key) as unknown;
    if ((current ?? null) !== original) {
      throw new Error('Sync data changed while the master key was being rotated');
    }
  }
  if (useIdb) {
    for (const [key, original] of idbOriginals) {
      const current = await idbGetSyncRecord(key);
      if (!encryptedRecordsEqual(current, original)) {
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

  const committed: string[] = [];
  const committedIdb: string[] = [];
  try {
    for (const [key, replacement] of replacements) {
      if (this.saveToStorage(key, replacement) === false) {
        throw new Error(`Unable to persist re-encrypted sync record: ${key}`);
      }
      committed.push(key);
    }
    for (const [key, replacement] of idbReplacements) {
      await idbPutSyncRecord(key, replacement);
      committedIdb.push(key);
    }
    if (this.saveToStorage(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG, newConfig) === false) {
      throw new Error('Unable to persist the new master key configuration');
    }
  } catch (error) {
    for (const key of committedIdb.reverse()) {
      const original = idbOriginals.get(key);
      if (original != null) await idbPutSyncRecord(key, original).catch(() => {});
      else await idbDeleteSyncRecord(key).catch(() => {});
    }
    for (const key of committed.reverse()) {
      const original = originals.get(key);
      if (original !== undefined) this.saveToStorage(key, original);
    }
    if (previousConfig) this.saveToStorage(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG, previousConfig);
    else this.removeFromStorage(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG);
    throw error;
  }
}
