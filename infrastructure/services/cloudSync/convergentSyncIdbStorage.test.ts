import assert from 'node:assert/strict';
import test from 'node:test';

import { installFakeIndexedDb } from '../../../application/state/testSupport/fakeIndexedDb.ts';
import { createConvergentSyncStateFromPayload } from '../../../domain/convergentSync/index.ts';
import {
  SYNC_STORAGE_KEYS,
  type ConvergentProviderBaselineV2,
  type MasterKeyConfig,
  type SyncPayload,
} from '../../../domain/sync.ts';
import {
  CONVERGENT_SYNC_IDB_STORE,
  idbGetSyncRecord,
  resetConvergentSyncIdbForTests,
} from './convergentSyncIdbStorage.ts';
import {
  clearConvergentSyncStorageImpl,
  loadConvergentProviderBaselineImpl,
  loadConvergentReplicaImpl,
  reencryptSyncStorageImpl,
  saveConvergentProviderBaselineImpl,
  saveConvergentReplicaImpl,
} from './convergentSyncStorageMethods.ts';
import {
  decryptLocalStorageValue,
  encryptLocalStorageValue,
  encryptSyncRecordBytes,
} from './encryptedLocalStorage.ts';

const NOW = 1_700_000_000_000;

function samplePayload(): SyncPayload {
  return {
    hosts: [],
    keys: [],
    snippets: [],
    customGroups: [],
    syncedAt: NOW,
  };
}

async function generateKey(): Promise<CryptoKey> {
  return crypto.subtle.generateKey({ name: 'AES-GCM', length: 256 }, true, ['encrypt', 'decrypt']);
}

async function encryptLegacyUncompressedBase64(value: unknown, key: CryptoKey): Promise<string> {
  const data = new TextEncoder().encode(JSON.stringify(value));
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const encrypted = await crypto.subtle.encrypt({ name: 'AES-GCM', iv }, key, data);
  const combined = new Uint8Array(iv.length + encrypted.byteLength);
  combined.set(iv);
  combined.set(new Uint8Array(encrypted), iv.length);
  let binary = '';
  for (let i = 0; i < combined.length; i += 1) {
    binary += String.fromCharCode(combined[i]);
  }
  return btoa(binary);
}

function createManager(storage: Map<string, unknown>, derivedKey: CryptoKey) {
  return {
    state: {
      unlockedKey: { derivedKey },
      providers: { github: {}, webdav: {} },
    },
    loadFromStorage(storageKey: string) {
      return storage.get(storageKey) ?? null;
    },
    saveToStorage(storageKey: string, value: unknown) {
      storage.set(storageKey, value);
      return true;
    },
    removeFromStorage(storageKey: string) {
      storage.delete(storageKey);
    },
    syncBaseKey(provider?: string) {
      return `${SYNC_STORAGE_KEYS.SYNC_BASE_PAYLOAD}${provider ? `_${provider}` : ''}`;
    },
    syncSnapshotsKey(provider?: string) {
      return `netcatty_sync_snapshots_v1${provider ? `_${provider}` : ''}`;
    },
    convergentProviderBaselineKey(provider: string) {
      return `${SYNC_STORAGE_KEYS.CONVERGENT_PROVIDER_BASELINE}_${provider}`;
    },
  };
}

test('encryptedLocalStorage compresses large payloads with gzip and remains compatible with legacy uncompressed ciphertext', async () => {
  const key = await generateKey();
  const large = {
    entries: Array.from({ length: 200 }, (_, i) => ({
      id: `session-${i}`,
      title: 'Repeated AI chat message content for compression ratio check',
      body: 'The quick brown fox jumps over the lazy dog. '.repeat(20),
    })),
  };

  const legacyEncoded = await encryptLegacyUncompressedBase64(large, key);
  const compressedBytes = await encryptSyncRecordBytes(large, key);
  const compressedEncoded = await encryptLocalStorageValue(large, key);

  assert.ok(
    compressedBytes.byteLength < legacyEncoded.length * 0.25,
    `expected gzip + binary bytes (${compressedBytes.byteLength}) to be much smaller than legacy base64 (${legacyEncoded.length})`,
  );
  assert.deepEqual(await decryptLocalStorageValue(legacyEncoded, key), large);
  assert.deepEqual(await decryptLocalStorageValue(compressedBytes, key), large);
  assert.deepEqual(await decryptLocalStorageValue(compressedEncoded, key), large);
});

test('convergent replica and baselines offload to IndexedDB and reclaim legacy localStorage slots', async () => {
  const fake = installFakeIndexedDb();
  resetConvergentSyncIdbForTests();
  try {
    const storage = new Map<string, unknown>();
    const key = await generateKey();
    const subject = createManager(storage, key);
    const state = createConvergentSyncStateFromPayload(samplePayload(), 'device-a', NOW);
    const baselineKey = subject.convergentProviderBaselineKey('webdav');

    // Seed stale legacy localStorage entries.
    storage.set(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA, 'stale-replica');
    storage.set(baselineKey, 'stale-baseline');

    const baseline: ConvergentProviderBaselineV2 = {
      schemaVersion: 2,
      provider: 'webdav',
      remoteVersion: 12,
      remoteUpdatedAt: NOW,
      remoteDeviceId: 'device-a',
      materializedPayload: samplePayload(),
      state,
    };

    await saveConvergentReplicaImpl.call(subject, { schemaVersion: 2, state, updatedAt: NOW });
    await saveConvergentProviderBaselineImpl.call(subject, baseline);

    // Legacy localStorage slots should be removed after IDB persistence.
    assert.equal(storage.has(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA), false);
    assert.equal(storage.has(baselineKey), false);

    // IndexedDB should store raw Uint8Array ciphertext.
    const storedReplica = await idbGetSyncRecord(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA);
    const storedBaseline = await idbGetSyncRecord(baselineKey);
    assert.ok(storedReplica instanceof Uint8Array);
    assert.ok(storedBaseline instanceof Uint8Array);

    const loadedReplica = await loadConvergentReplicaImpl.call(subject);
    const loadedBaseline = await loadConvergentProviderBaselineImpl.call(subject, 'webdav');
    assert.equal(loadedReplica?.updatedAt, NOW);
    assert.equal(loadedBaseline?.remoteVersion, 12);
  } finally {
    resetConvergentSyncIdbForTests();
    fake.restore();
  }
});

test('loading a legacy baseline keeps the recoverable local copy until an explicit save', async () => {
  const fake = installFakeIndexedDb();
  resetConvergentSyncIdbForTests();
  try {
    const storage = new Map<string, unknown>();
    const key = await generateKey();
    const subject = createManager(storage, key);
    const state = createConvergentSyncStateFromPayload(samplePayload(), 'device-a', NOW);
    const baselineKey = subject.convergentProviderBaselineKey('github');
    const baseline: ConvergentProviderBaselineV2 = {
      schemaVersion: 2,
      provider: 'github',
      remoteVersion: 99,
      remoteUpdatedAt: NOW,
      remoteDeviceId: 'device-a',
      materializedPayload: samplePayload(),
      state,
    };

    const original = await encryptLegacyUncompressedBase64(baseline, key);
    storage.set(baselineKey, original);

    const loaded = await loadConvergentProviderBaselineImpl.call(subject, 'github');
    assert.equal(loaded?.remoteVersion, 99);
    assert.equal(storage.get(baselineKey), original);
    assert.equal(await idbGetSyncRecord(baselineKey), null);

    await saveConvergentProviderBaselineImpl.call(subject, baseline);
    assert.equal(storage.has(baselineKey), false);
    assert.ok((await idbGetSyncRecord(baselineKey)) instanceof Uint8Array);
  } finally {
    resetConvergentSyncIdbForTests();
    fake.restore();
  }
});

test('falls back to localStorage when IndexedDB fails to open and surfaces quota error clearly', async () => {
  const fake = installFakeIndexedDb({ failOpen: true });
  resetConvergentSyncIdbForTests();
  try {
    const storage = new Map<string, unknown>();
    const key = await generateKey();
    const subject = createManager(storage, key);
    const state = createConvergentSyncStateFromPayload(samplePayload(), 'device-a', NOW);

    await saveConvergentReplicaImpl.call(subject, { schemaVersion: 2, state, updatedAt: NOW });
    assert.equal(typeof storage.get(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA), 'string');
    assert.equal((await loadConvergentReplicaImpl.call(subject))?.updatedAt, NOW);

    subject.saveToStorage = () => false;
    await assert.rejects(
      () => saveConvergentReplicaImpl.call(subject, { schemaVersion: 2, state, updatedAt: NOW }),
      /local storage quota exceeded/i,
    );
  } finally {
    resetConvergentSyncIdbForTests();
    fake.restore();
  }
});

test('master key rotation re-encrypts IndexedDB records and rolls them back on config commit failure', async () => {
  const fake = installFakeIndexedDb();
  resetConvergentSyncIdbForTests();
  try {
    const storage = new Map<string, unknown>();
    const oldKey = await generateKey();
    const newKey = await generateKey();
    const subject = createManager(storage, oldKey);
    const state = createConvergentSyncStateFromPayload(samplePayload(), 'device-a', NOW);
    const baselineKey = subject.convergentProviderBaselineKey('webdav');

    const oldConfig: MasterKeyConfig = {
      verificationHash: 'old',
      salt: 'old-salt',
      kdf: 'PBKDF2',
      createdAt: NOW,
    };
    const newConfig: MasterKeyConfig = { ...oldConfig, verificationHash: 'new', salt: 'new-salt' };
    storage.set(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG, oldConfig);

    await saveConvergentReplicaImpl.call(subject, { schemaVersion: 2, state, updatedAt: NOW });
    await saveConvergentProviderBaselineImpl.call(subject, {
      schemaVersion: 2,
      provider: 'webdav',
      remoteVersion: 7,
      remoteUpdatedAt: NOW,
      remoteDeviceId: 'device-a',
      materializedPayload: samplePayload(),
      state,
    });

    // Simulate config commit failure -> IDB records must roll back to oldKey ciphertext.
    const originalSave = subject.saveToStorage.bind(subject);
    let failOnce = true;
    subject.saveToStorage = (storageKey: string, value: unknown) => {
      if (storageKey === SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG && failOnce) {
        failOnce = false;
        return false;
      }
      return originalSave(storageKey, value);
    };

    await assert.rejects(
      () => reencryptSyncStorageImpl.call(subject, oldKey, newKey, newConfig),
      /Unable to persist the new master key configuration/,
    );
    const rolledBack = await idbGetSyncRecord(baselineKey);
    assert.ok(rolledBack instanceof Uint8Array);
    assert.equal(
      (await decryptLocalStorageValue<ConvergentProviderBaselineV2>(rolledBack, oldKey)).remoteVersion,
      7,
    );

    // Retry cleanly -> IDB records should now decrypt with newKey only.
    await reencryptSyncStorageImpl.call(subject, oldKey, newKey, newConfig);
    const rotated = await idbGetSyncRecord(baselineKey);
    assert.ok(rotated instanceof Uint8Array);
    assert.equal(
      (await decryptLocalStorageValue<ConvergentProviderBaselineV2>(rotated, newKey)).remoteVersion,
      7,
    );
    await assert.rejects(() => decryptLocalStorageValue(rotated, oldKey));

    // Clear removes both IndexedDB and localStorage entries.
    clearConvergentSyncStorageImpl.call(subject, true);
    await new Promise((resolve) => setTimeout(resolve, 20));
    assert.equal(fake.db.dumpStore(CONVERGENT_SYNC_IDB_STORE).length, 0);
  } finally {
    resetConvergentSyncIdbForTests();
    fake.restore();
  }
});

test('fallback write to localStorage invalidates any stale IndexedDB record so reads never roll back', async () => {
  const fake = installFakeIndexedDb();
  resetConvergentSyncIdbForTests();
  try {
    const storage = new Map<string, unknown>();
    const key = await generateKey();
    const subject = createManager(storage, key);
    const state = createConvergentSyncStateFromPayload(samplePayload(), 'device-a', NOW);

    // 1. Persist v1 into IndexedDB.
    await saveConvergentReplicaImpl.call(subject, { schemaVersion: 2, state, updatedAt: NOW });

    // 2. Make the next IndexedDB put fail while delete still works -> must clear IDB before falling back.
    const store = fake.db.getOrCreateStore(CONVERGENT_SYNC_IDB_STORE);
    const originalPut = store.put.bind(store);
    store.put = () => {
      throw new Error('simulated IDB put failure');
    };

    try {
      await saveConvergentReplicaImpl.call(subject, { schemaVersion: 2, state, updatedAt: NOW + 5000 });
    } finally {
      store.put = originalPut;
    }

    // Subsequent read must return the newer fallback record (NOW + 5000), NOT the stale IDB record (NOW).
    const loaded = await loadConvergentReplicaImpl.call(subject);
    assert.equal(loaded?.updatedAt, NOW + 5000);
  } finally {
    resetConvergentSyncIdbForTests();
    fake.restore();
  }
});

test('failed IndexedDB put plus failed localStorage fallback preserves the last durable IndexedDB replica', async () => {
  let putAttempts = 0;
  const fake = installFakeIndexedDb({
    onOperation: (_storeName, op) => {
      if (op === 'put') {
        putAttempts += 1;
        if (putAttempts >= 2) {
          throw new Error('simulated IDB put failure');
        }
      }
    },
  });
  resetConvergentSyncIdbForTests();
  try {
    const storage = new Map<string, unknown>();
    const key = await generateKey();
    const subject = createManager(storage, key);
    const state = createConvergentSyncStateFromPayload(samplePayload(), 'device-a', NOW);

    // 1. Persist v1 into IndexedDB.
    await saveConvergentReplicaImpl.call(subject, { schemaVersion: 2, state, updatedAt: NOW });

    // 2. Fail both IDB put and localStorage fallback -> last durable IDB replica must survive!
    subject.saveToStorage = () => false;

    await assert.rejects(
      () => saveConvergentReplicaImpl.call(subject, { schemaVersion: 2, state, updatedAt: NOW + 5000 }),
      /local storage quota exceeded/i,
    );

    // The previous durable replica in IndexedDB must remain intact and readable.
    const surviving = await loadConvergentReplicaImpl.call(subject);
    assert.equal(surviving?.updatedAt, NOW);
  } finally {
    resetConvergentSyncIdbForTests();
    fake.restore();
  }
});

test('idbPutSyncRecordIfAbsent does not overwrite an existing newer IndexedDB record', async () => {
  const fake = installFakeIndexedDb();
  resetConvergentSyncIdbForTests();
  try {
    const { idbPutSyncRecordIfAbsent } = await import('./convergentSyncIdbStorage.ts');
    const first = new Uint8Array([1, 2, 3]);
    const stale = new Uint8Array([9, 9, 9]);

    assert.equal(await idbPutSyncRecordIfAbsent('replica_key', first), true);
    assert.equal(await idbPutSyncRecordIfAbsent('replica_key', stale), false);

    const stored = await idbGetSyncRecord('replica_key');
    assert.deepEqual(stored, first);
  } finally {
    resetConvergentSyncIdbForTests();
    fake.restore();
  }
});
