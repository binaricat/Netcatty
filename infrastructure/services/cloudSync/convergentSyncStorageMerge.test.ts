import assert from 'node:assert/strict';
import test from 'node:test';

import { createConvergentSyncStateFromPayload } from '../../../domain/convergentSync/index.ts';
import { SYNC_STORAGE_KEYS, type MasterKeyConfig, type SyncPayload } from '../../../domain/sync.ts';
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
} from './encryptedLocalStorage.ts';
import {
  idbGetSyncBlob,
  resetSyncBlobIdbForTests,
} from './syncBlobIdbStorage.ts';
import { installFakeIndexedDb } from '../../../application/state/testSupport/fakeIndexedDb.ts';

const NOW = 1_700_000_000_000;

function payload(): SyncPayload {
  return {
    hosts: [],
    keys: [],
    snippets: [],
    customGroups: [],
    syncedAt: NOW,
  };
}

async function key(): Promise<CryptoKey> {
  return crypto.subtle.generateKey({ name: 'AES-GCM', length: 256 }, true, ['encrypt', 'decrypt']);
}

function manager(storage: Map<string, unknown>, derivedKey: CryptoKey) {
  return {
    state: { unlockedKey: { derivedKey } },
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

function withFakeIndexedDb<T>(run: () => Promise<T>): Promise<T> {
  resetSyncBlobIdbForTests();
  const fake = installFakeIndexedDb();
  return run().finally(() => {
    fake.restore();
    resetSyncBlobIdbForTests();
  });
}

function baselineRecord(
  state: ReturnType<typeof createConvergentSyncStateFromPayload>,
  remoteUpdatedAt = NOW,
  remoteVersion = 7,
) {
  return {
    schemaVersion: 2 as const,
    provider: 's3' as const,
    remoteVersion,
    remoteUpdatedAt,
    remoteDeviceId: 'device-b',
    materializedPayload: payload(),
    state,
  };
}

test('convergent replica and provider baselines persist in IndexedDB', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const encryptionKey = await key();
    const subject = manager(storage, encryptionKey);
    const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);
    const baselineKey = subject.convergentProviderBaselineKey('s3');

    await saveConvergentReplicaImpl.call(subject, { schemaVersion: 2, state, updatedAt: NOW });
    await saveConvergentProviderBaselineImpl.call(subject, baselineRecord(state));

    assert.equal(storage.has(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA), false);
    assert.equal(storage.has(baselineKey), false);
    assert.equal(typeof await idbGetSyncBlob(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA), 'string');
    assert.equal(typeof await idbGetSyncBlob(baselineKey), 'string');

    assert.equal((await loadConvergentReplicaImpl.call(subject))?.updatedAt, NOW);
    const loaded = await loadConvergentProviderBaselineImpl.call(subject, 's3');
    assert.equal(loaded?.provider, 's3');
    assert.equal(loaded?.remoteVersion, 7);
  });
});

test('legacy localStorage records migrate to IndexedDB on first read', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const encryptionKey = await key();
    const subject = manager(storage, encryptionKey);
    const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);
    const baselineKey = subject.convergentProviderBaselineKey('s3');
    storage.set(
      SYNC_STORAGE_KEYS.CONVERGENT_REPLICA,
      await encryptLocalStorageValue({ schemaVersion: 2, state, updatedAt: NOW }, encryptionKey),
    );
    storage.set(baselineKey, await encryptLocalStorageValue(baselineRecord(state), encryptionKey));

    assert.deepEqual((await loadConvergentReplicaImpl.call(subject))?.state, state);
    assert.equal((await loadConvergentProviderBaselineImpl.call(subject, 's3'))?.remoteVersion, 7);

    assert.equal(storage.has(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA), false);
    assert.equal(storage.has(baselineKey), false);
    assert.equal(typeof await idbGetSyncBlob(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA), 'string');
    assert.equal(typeof await idbGetSyncBlob(baselineKey), 'string');
  });
});

test('a newer downgraded-client replica beats the stale IndexedDB copy', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const encryptionKey = await key();
    const subject = manager(storage, encryptionKey);
    const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);

    // Post-migration: IndexedDB holds the migrated copy, then an older client
    // (which cannot see IndexedDB) writes a newer one to localStorage before
    // the user upgrades again.
    await saveConvergentReplicaImpl.call(subject, { schemaVersion: 2, state, updatedAt: NOW });
    storage.set(
      SYNC_STORAGE_KEYS.CONVERGENT_REPLICA,
      await encryptLocalStorageValue(
        { schemaVersion: 2, state, updatedAt: NOW + 5_000 },
        encryptionKey,
      ),
    );

    assert.equal((await loadConvergentReplicaImpl.call(subject))?.updatedAt, NOW + 5_000);
    assert.equal(storage.has(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA), false);
    const migrated = await idbGetSyncBlob(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA);
    assert.equal(
      (await decryptLocalStorageValue<{ updatedAt: number }>(migrated as string, encryptionKey)).updatedAt,
      NOW + 5_000,
    );
  });
});

test('a stale downgraded-client replica is reclaimed when IndexedDB is newer', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const encryptionKey = await key();
    const subject = manager(storage, encryptionKey);
    const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);

    await saveConvergentReplicaImpl.call(subject, { schemaVersion: 2, state, updatedAt: NOW + 5_000 });
    storage.set(
      SYNC_STORAGE_KEYS.CONVERGENT_REPLICA,
      await encryptLocalStorageValue({ schemaVersion: 2, state, updatedAt: NOW }, encryptionKey),
    );

    assert.equal((await loadConvergentReplicaImpl.call(subject))?.updatedAt, NOW + 5_000);
    assert.equal(storage.has(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA), false);
  });
});

test('a newer downgraded-client baseline beats the stale IndexedDB copy', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const encryptionKey = await key();
    const subject = manager(storage, encryptionKey);
    const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);
    const baselineKey = subject.convergentProviderBaselineKey('s3');

    await saveConvergentProviderBaselineImpl.call(subject, baselineRecord(state, NOW, 7));
    storage.set(
      baselineKey,
      await encryptLocalStorageValue(baselineRecord(state, NOW + 5_000, 8), encryptionKey),
    );

    const loaded = await loadConvergentProviderBaselineImpl.call(subject, 's3');
    assert.equal(loaded?.remoteUpdatedAt, NOW + 5_000);
    assert.equal(loaded?.remoteVersion, 8);
    assert.equal(storage.has(baselineKey), false);
  });
});

test('saving keeps a legacy copy until a read proves it is stale', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const encryptionKey = await key();
    const subject = manager(storage, encryptionKey);
    const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);
    const replicaKey = SYNC_STORAGE_KEYS.CONVERGENT_REPLICA;
    const legacyCiphertext = await encryptLocalStorageValue(
      { schemaVersion: 2, state, updatedAt: NOW + 5_000 },
      encryptionKey,
    );
    storage.set(replicaKey, legacyCiphertext);

    await saveConvergentReplicaImpl.call(subject, { schemaVersion: 2, state, updatedAt: NOW });

    // Save must not delete a potentially newer older-client write.
    assert.equal(storage.get(replicaKey), legacyCiphertext);
    assert.equal((await loadConvergentReplicaImpl.call(subject))?.updatedAt, NOW + 5_000);
  });
});

test('clearing convergent sync state removes IndexedDB and legacy copies', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const encryptionKey = await key();
    const subject = manager(storage, encryptionKey);
    const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);
    const baselineKey = subject.convergentProviderBaselineKey('s3');
    await saveConvergentProviderBaselineImpl.call(subject, baselineRecord(state));
    await saveConvergentReplicaImpl.call(subject, { schemaVersion: 2, state, updatedAt: NOW });
    storage.set(baselineKey, 'legacy-ciphertext');

    await clearConvergentSyncStorageImpl.call(subject, true);

    assert.equal(await idbGetSyncBlob(baselineKey), null);
    assert.equal(await idbGetSyncBlob(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA), null);
    assert.equal(storage.has(baselineKey), false);
    assert.equal(storage.has(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA), false);
  });
});

test('master key rotation re-encrypts both IndexedDB and legacy copies', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const oldKey = await key();
    const newKey = await key();
    const subject = manager(storage, oldKey);
    const oldConfig: MasterKeyConfig = {
      verificationHash: 'old',
      salt: 'old-salt',
      kdf: 'PBKDF2',
      createdAt: NOW,
    };
    const newConfig: MasterKeyConfig = { ...oldConfig, verificationHash: 'new', salt: 'new-salt' };
    storage.set(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG, oldConfig);
    const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);
    const replicaKey = SYNC_STORAGE_KEYS.CONVERGENT_REPLICA;
    await saveConvergentReplicaImpl.call(subject, { schemaVersion: 2, state, updatedAt: NOW });
    storage.set(
      replicaKey,
      await encryptLocalStorageValue({ schemaVersion: 2, state, updatedAt: NOW + 5_000 }, oldKey),
    );

    await reencryptSyncStorageImpl.call(subject, oldKey, newKey, newConfig);

    const idbRotated = await idbGetSyncBlob(replicaKey);
    const legacyRotated = storage.get(replicaKey) as string;
    assert.equal(typeof idbRotated, 'string');
    assert.equal(typeof legacyRotated, 'string');
    await decryptLocalStorageValue(idbRotated as string, newKey);
    await decryptLocalStorageValue(legacyRotated, newKey);
    await assert.rejects(() => decryptLocalStorageValue(legacyRotated, oldKey));
    // The newer legacy write survives rotation and still wins on load.
    subject.state.unlockedKey.derivedKey = newKey;
    assert.equal((await loadConvergentReplicaImpl.call(subject))?.updatedAt, NOW + 5_000);
  });
});
