import assert from 'node:assert/strict';
import test from 'node:test';

import { createConvergentSyncStateFromPayload } from '../../../domain/convergentSync/index.ts';
import { SYNC_STORAGE_KEYS, type MasterKeyConfig, type SyncPayload } from '../../../domain/sync.ts';
import {
  clearConvergentSyncStorageImpl,
  convergentProviderBaselineIdentityKey,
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
  idbPutSyncBlob,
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
  materializedPayload: SyncPayload = payload(),
) {
  return {
    schemaVersion: 2 as const,
    provider: 's3' as const,
    remoteVersion,
    remoteUpdatedAt,
    remoteDeviceId: 'device-b',
    materializedPayload,
    state,
  };
}

function withProvider(
  subject: ReturnType<typeof manager>,
  config: Record<string, unknown>,
): void {
  (subject.state as { providers?: Record<string, unknown> }).providers = { s3: { config } };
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

    assert.equal(typeof storage.get(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA), 'string');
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

    assert.equal(typeof storage.get(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA), 'string');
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
    // The replica stays readable from localStorage for a later rollback.
    const mirrored = storage.get(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA) as string;
    assert.equal(typeof mirrored, 'string');
    assert.equal(
      (await decryptLocalStorageValue<{ updatedAt: number }>(mirrored, encryptionKey)).updatedAt,
      NOW + 5_000,
    );
    const migrated = await idbGetSyncBlob(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA);
    assert.equal(
      (await decryptLocalStorageValue<{ updatedAt: number }>(migrated as string, encryptionKey)).updatedAt,
      NOW + 5_000,
    );
  });
});

test('a stale downgraded-client replica mirror is refreshed when IndexedDB is newer', async () => {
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
    const mirrored = storage.get(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA) as string;
    assert.equal(typeof mirrored, 'string');
    assert.equal(
      (await decryptLocalStorageValue<{ updatedAt: number }>(mirrored, encryptionKey)).updatedAt,
      NOW + 5_000,
    );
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

test('the released client can still read the replica after an upgrade', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const encryptionKey = await key();
    const subject = manager(storage, encryptionKey);
    const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);
    storage.set(
      SYNC_STORAGE_KEYS.CONVERGENT_REPLICA,
      await encryptLocalStorageValue({ schemaVersion: 2, state, updatedAt: NOW }, encryptionKey),
    );

    await loadConvergentReplicaImpl.call(subject);

    // v1.2.1 only reads localStorage; its reader must keep working.
    const releasedReaderCopy = storage.get(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA) as string;
    assert.equal(typeof releasedReaderCopy, 'string');
    assert.equal(
      (await decryptLocalStorageValue<{ updatedAt: number }>(releasedReaderCopy, encryptionKey)).updatedAt,
      NOW,
    );
  });
});

test('a provider baseline is trusted while its connection identity matches', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const encryptionKey = await key();
    const subject = manager(storage, encryptionKey);
    withProvider(subject, { bucket: 'A' });
    const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);

    await saveConvergentProviderBaselineImpl.call(subject, baselineRecord(state));
    assert.equal(
      typeof await idbGetSyncBlob(convergentProviderBaselineIdentityKey('s3')),
      'string',
    );

    const loaded = await loadConvergentProviderBaselineImpl.call(subject, 's3');
    assert.equal(loaded?.provider, 's3');
    assert.equal(loaded?.remoteVersion, 7);
  });
});

test('a baseline is dropped when a released client changes the bucket', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const encryptionKey = await key();
    const subject = manager(storage, encryptionKey);
    withProvider(subject, { bucket: 'A' });
    const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);
    const baselineKey = subject.convergentProviderBaselineKey('s3');
    const identityKey = convergentProviderBaselineIdentityKey('s3');

    await saveConvergentProviderBaselineImpl.call(subject, baselineRecord(state));
    assert.equal(typeof await idbGetSyncBlob(baselineKey), 'string');
    assert.equal(typeof await idbGetSyncBlob(identityKey), 'string');

    // Simulate v1.2.1 disconnect/connect to bucket B. It can only touch
    // localStorage, so the IndexedDB baseline and stamp remain.
    withProvider(subject, { bucket: 'B' });

    assert.equal(await loadConvergentProviderBaselineImpl.call(subject, 's3'), null);
    assert.equal(await idbGetSyncBlob(baselineKey), null);
    assert.equal(await idbGetSyncBlob(identityKey), null);
  });
});

test('bucket invalidation also drops a chat history larger than the localStorage quota', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const encryptionKey = await key();
    const subject = manager(storage, encryptionKey);
    withProvider(subject, { bucket: 'A' });
    const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);
    const baselineKey = subject.convergentProviderBaselineKey('s3');
    const bigPayload: SyncPayload = {
      ...payload(),
      settings: { customCSS: 'x'.repeat(6_000_000) },
    };

    await saveConvergentProviderBaselineImpl.call(
      subject,
      baselineRecord(state, NOW, 7, bigPayload),
    );
    // The large baseline lives only in IndexedDB.
    assert.equal(storage.has(baselineKey), false);
    assert.equal(typeof await idbGetSyncBlob(baselineKey), 'string');

    withProvider(subject, { bucket: 'B' });
    assert.equal(await loadConvergentProviderBaselineImpl.call(subject, 's3'), null);
    assert.equal(await idbGetSyncBlob(baselineKey), null);
  });
});

test('migrating a legacy baseline stamps the current connection identity', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const encryptionKey = await key();
    const subject = manager(storage, encryptionKey);
    withProvider(subject, { bucket: 'A' });
    const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);
    const baselineKey = subject.convergentProviderBaselineKey('s3');
    const identityKey = convergentProviderBaselineIdentityKey('s3');
    storage.set(baselineKey, await encryptLocalStorageValue(baselineRecord(state), encryptionKey));

    assert.equal((await loadConvergentProviderBaselineImpl.call(subject, 's3'))?.remoteVersion, 7);
    assert.equal(typeof await idbGetSyncBlob(baselineKey), 'string');
    assert.equal(typeof await idbGetSyncBlob(identityKey), 'string');

    withProvider(subject, { bucket: 'B' });
    assert.equal(await loadConvergentProviderBaselineImpl.call(subject, 's3'), null);
  });
});

test('recovers current-key legacy replica and baseline when IndexedDB holds old-key ciphertext', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const oldKey = await key();
    const newKey = await key();
    const subject = manager(storage, oldKey);
    withProvider(subject, { bucket: 'A' });
    const oldState = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);
    const rotatedState = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW + 100);
    const replicaKey = SYNC_STORAGE_KEYS.CONVERGENT_REPLICA;
    const baselineKey = subject.convergentProviderBaselineKey('s3');

    // Save under the old key so both IndexedDB and localStorage are populated.
    await saveConvergentReplicaImpl.call(subject, { schemaVersion: 2, state: oldState, updatedAt: NOW });
    await saveConvergentProviderBaselineImpl.call(subject, baselineRecord(oldState, NOW, 7));

    // Simulate a downgraded client rotating the master key: only localStorage is re-encrypted.
    storage.set(
      replicaKey,
      await encryptLocalStorageValue({ schemaVersion: 2, state: rotatedState, updatedAt: NOW + 100 }, newKey),
    );
    storage.set(
      baselineKey,
      await encryptLocalStorageValue(baselineRecord(rotatedState, NOW + 100, 8), newKey),
    );

    // Return to this version with the rotated key: both loads must recover and heal IndexedDB.
    subject.state.unlockedKey.derivedKey = newKey;
    const loadedReplica = await loadConvergentReplicaImpl.call(subject);
    assert.equal(loadedReplica?.updatedAt, NOW + 100);
    assert.equal(
      (await decryptLocalStorageValue<{ updatedAt: number }>(await idbGetSyncBlob(replicaKey) as string, newKey)).updatedAt,
      NOW + 100,
    );

    const loadedBaseline = await loadConvergentProviderBaselineImpl.call(subject, 's3');
    assert.equal(loadedBaseline?.remoteVersion, 8);
    assert.equal(
      (await decryptLocalStorageValue<{ remoteVersion: number }>(await idbGetSyncBlob(baselineKey) as string, newKey)).remoteVersion,
      8,
    );
    assert.equal(storage.has(baselineKey), false);
  });
});

test('orders migrated provider baselines by remoteVersion even when a newer revision has an earlier timestamp', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const encryptionKey = await key();
    const subject = manager(storage, encryptionKey);
    withProvider(subject, { bucket: 'A' });
    const stateV7 = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW + 5000);
    const stateV8 = createConvergentSyncStateFromPayload(payload(), 'device-b', NOW - 5000);
    const baselineKey = subject.convergentProviderBaselineKey('s3');

    // IndexedDB has version 7 written by a device with a fast clock.
    await saveConvergentProviderBaselineImpl.call(subject, baselineRecord(stateV7, NOW + 5000, 7));
    // Legacy localStorage has version 8 written by a device with a slower clock.
    storage.set(
      baselineKey,
      await encryptLocalStorageValue(baselineRecord(stateV8, NOW - 5000, 8), encryptionKey),
    );

    const loaded = await loadConvergentProviderBaselineImpl.call(subject, 's3');
    assert.equal(loaded?.remoteVersion, 8);
    assert.equal(loaded?.remoteUpdatedAt, NOW - 5000);
    assert.equal(storage.has(baselineKey), false);
    assert.equal(
      (await decryptLocalStorageValue<{ remoteVersion: number }>(await idbGetSyncBlob(baselineKey) as string, encryptionKey)).remoteVersion,
      8,
    );
  });
});

test('throws when both IndexedDB and legacy copies cannot be decrypted under the current key', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const oldKey = await key();
    const wrongKey = await key();
    const subject = manager(storage, oldKey);
    const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);

    await saveConvergentReplicaImpl.call(subject, { schemaVersion: 2, state, updatedAt: NOW });
    subject.state.unlockedKey.derivedKey = wrongKey;

    await assert.rejects(() => loadConvergentReplicaImpl.call(subject));
  });
});

test('preserves and migrates bucket B legacy baseline when bucket A IndexedDB baseline fails identity check', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const encryptionKey = await key();
    const subject = manager(storage, encryptionKey);
    withProvider(subject, { bucket: 'A' });
    const stateA = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);
    const stateB = createConvergentSyncStateFromPayload(payload(), 'device-b', NOW + 100);
    const baselineKey = subject.convergentProviderBaselineKey('s3');
    const identityKey = convergentProviderBaselineIdentityKey('s3');

    await saveConvergentProviderBaselineImpl.call(subject, baselineRecord(stateA, NOW, 7));
    const bucketAIdentity = await idbGetSyncBlob(identityKey);
    assert.equal(typeof bucketAIdentity, 'string');

    // Roll back, switch to bucket B, and sync on the downgraded client (writing bucket B's baseline to localStorage).
    withProvider(subject, { bucket: 'B' });
    storage.set(
      baselineKey,
      await encryptLocalStorageValue(baselineRecord(stateB, NOW + 100, 3), encryptionKey),
    );

    const loaded = await loadConvergentProviderBaselineImpl.call(subject, 's3');
    assert.equal(loaded?.remoteVersion, 3);
    assert.equal(loaded?.remoteUpdatedAt, NOW + 100);
    assert.equal(storage.has(baselineKey), false);
    assert.notEqual(await idbGetSyncBlob(identityKey), bucketAIdentity);
    assert.equal(
      (await decryptLocalStorageValue<{ remoteVersion: number }>(await idbGetSyncBlob(baselineKey) as string, encryptionKey)).remoteVersion,
      3,
    );
  });
});

test('stamps provider identity when master key rotation migrates a localStorage-only baseline', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const oldKey = await key();
    const newKey = await key();
    const subject = manager(storage, oldKey);
    withProvider(subject, { bucket: 'A' });
    const oldConfig: MasterKeyConfig = {
      verificationHash: 'old',
      salt: 'old-salt',
      kdf: 'PBKDF2',
      createdAt: NOW,
    };
    const newConfig: MasterKeyConfig = { ...oldConfig, verificationHash: 'new', salt: 'new-salt' };
    storage.set(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG, oldConfig);
    const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);
    const baselineKey = subject.convergentProviderBaselineKey('s3');
    const identityKey = convergentProviderBaselineIdentityKey('s3');

    // LocalStorage-only baseline before first upgrade load.
    storage.set(baselineKey, await encryptLocalStorageValue(baselineRecord(state, NOW, 9), oldKey));

    await reencryptSyncStorageImpl.call(subject, oldKey, newKey, newConfig);

    assert.equal(storage.has(baselineKey), false);
    assert.equal(typeof await idbGetSyncBlob(identityKey), 'string');
    subject.state.unlockedKey.derivedKey = newKey;
    const loaded = await loadConvergentProviderBaselineImpl.call(subject, 's3');
    assert.equal(loaded?.remoteVersion, 9);
  });
});

test('does not lose replica saves when the system clock moves backward between saves', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const encryptionKey = await key();
    const subject = manager(storage, encryptionKey);
    const firstState = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);
    const secondPayload: SyncPayload = {
      ...payload(),
      customGroups: ['after-clock-jump'],
    };
    const secondState = createConvergentSyncStateFromPayload(secondPayload, 'device-a', NOW - 60_000);

    await saveConvergentReplicaImpl.call(subject, { schemaVersion: 2, state: firstState, updatedAt: NOW });
    // System clock jumps backward before the next save.
    await saveConvergentReplicaImpl.call(subject, { schemaVersion: 2, state: secondState, updatedAt: NOW - 60_000 });

    const loaded = await loadConvergentReplicaImpl.call(subject);
    assert.ok((loaded?.updatedAt ?? 0) > NOW);
    assert.match(JSON.stringify(loaded?.state), /after-clock-jump/);
  });
});

test('preserves the localStorage replica mirror when key rotation migrates a localStorage-only replica', async () => {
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

    storage.set(
      SYNC_STORAGE_KEYS.CONVERGENT_REPLICA,
      await encryptLocalStorageValue({ schemaVersion: 2, state, updatedAt: NOW }, oldKey),
    );

    await reencryptSyncStorageImpl.call(subject, oldKey, newKey, newConfig);

    const idbRaw = await idbGetSyncBlob(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA);
    const legacyRaw = storage.get(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA);
    assert.equal(typeof idbRaw, 'string');
    assert.equal(typeof legacyRaw, 'string');
    const decodedLegacy = await decryptLocalStorageValue<{ updatedAt: number }>(legacyRaw as string, newKey);
    const decodedIdb = await decryptLocalStorageValue<{ updatedAt: number }>(idbRaw as string, newKey);
    assert.equal(decodedLegacy.updatedAt, NOW);
    assert.equal(decodedIdb.updatedAt, NOW);
  });
});

test('recovers readable legacy replica and baseline when IndexedDB holds pre-rollback ciphertext during key rotation', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const preRollbackKey = await key();
    const currentKey = await key();
    const nextKey = await key();
    const subject = manager(storage, currentKey);
    withProvider(subject, { bucket: 'A' });
    const oldConfig: MasterKeyConfig = {
      verificationHash: 'current',
      salt: 'current-salt',
      kdf: 'PBKDF2',
      createdAt: NOW,
    };
    const newConfig: MasterKeyConfig = { ...oldConfig, verificationHash: 'next', salt: 'next-salt' };
    storage.set(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG, oldConfig);

    const staleState = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);
    const currentPayload: SyncPayload = { ...payload(), customGroups: ['recovered-on-rotate'] };
    const currentState = createConvergentSyncStateFromPayload(currentPayload, 'device-a', NOW + 100);
    const baselineKey = subject.convergentProviderBaselineKey('s3');
    const identityKey = convergentProviderBaselineIdentityKey('s3');

    // IndexedDB still holds pre-rollback ciphertext, while localStorage has the current-key records.
    await idbPutSyncBlob(
      SYNC_STORAGE_KEYS.CONVERGENT_REPLICA,
      await encryptLocalStorageValue({ schemaVersion: 2, state: staleState, updatedAt: NOW }, preRollbackKey),
    );
    storage.set(
      SYNC_STORAGE_KEYS.CONVERGENT_REPLICA,
      await encryptLocalStorageValue({ schemaVersion: 2, state: currentState, updatedAt: NOW + 100 }, currentKey),
    );
    await idbPutSyncBlob(
      baselineKey,
      await encryptLocalStorageValue(baselineRecord(staleState, NOW, 1), preRollbackKey),
    );
    storage.set(
      baselineKey,
      await encryptLocalStorageValue(baselineRecord(currentState, NOW + 100, 4), currentKey),
    );

    await reencryptSyncStorageImpl.call(subject, currentKey, nextKey, newConfig);

    subject.state.unlockedKey.derivedKey = nextKey;
    const loadedReplica = await loadConvergentReplicaImpl.call(subject);
    assert.match(JSON.stringify(loadedReplica?.state), /recovered-on-rotate/);
    const legacyReplicaRaw = storage.get(SYNC_STORAGE_KEYS.CONVERGENT_REPLICA);
    assert.equal(typeof legacyReplicaRaw, 'string');
    const decodedLegacyReplica = await decryptLocalStorageValue<{ updatedAt: number }>(legacyReplicaRaw as string, nextKey);
    assert.equal(decodedLegacyReplica.updatedAt, NOW + 100);

    const loadedBaseline = await loadConvergentProviderBaselineImpl.call(subject, 's3');
    assert.equal(loadedBaseline?.remoteVersion, 4);
    assert.equal(storage.has(baselineKey), false);
    assert.equal(typeof await idbGetSyncBlob(identityKey), 'string');
  });
});

test('fails key rotation when IndexedDB ciphertext is unreadable and no readable legacy copy exists', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const wrongKey = await key();
    const currentKey = await key();
    const nextKey = await key();
    const subject = manager(storage, currentKey);
    const oldConfig: MasterKeyConfig = {
      verificationHash: 'current',
      salt: 'current-salt',
      kdf: 'PBKDF2',
      createdAt: NOW,
    };
    const newConfig: MasterKeyConfig = { ...oldConfig, verificationHash: 'next', salt: 'next-salt' };
    storage.set(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG, oldConfig);
    const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);

    await idbPutSyncBlob(
      SYNC_STORAGE_KEYS.CONVERGENT_REPLICA,
      await encryptLocalStorageValue({ schemaVersion: 2, state, updatedAt: NOW }, wrongKey),
    );

    await assert.rejects(() => reencryptSyncStorageImpl.call(subject, currentKey, nextKey, newConfig));
  });
});

test('keeps provider baseline trusted when OAuth profile metadata changes for the same account ID', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const encryptionKey = await key();
    const subject = manager(storage, encryptionKey);
    subject.state.providers = {
      github: {
        provider: 'github',
        status: 'connected',
        account: {
          id: 'gh-user-42',
          name: 'Original Name',
          email: 'old@example.com',
          avatarUrl: 'https://example.com/old.png',
        },
        resourceId: 'gist-123',
      },
    };
    const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);

    await saveConvergentProviderBaselineImpl.call(subject, {
      ...baselineRecord(state, NOW, 5),
      provider: 'github' as const,
    });

    // Same account re-authenticates with updated profile metadata.
    subject.state.providers.github = {
      ...subject.state.providers.github,
      account: {
        id: 'gh-user-42',
        name: 'Updated Name',
        email: 'new@example.com',
        avatarUrl: 'https://example.com/new.png',
      },
    };

    const sameAccountLoaded = await loadConvergentProviderBaselineImpl.call(subject, 'github');
    assert.equal(sameAccountLoaded?.remoteVersion, 5);

    // Switching to a different account ID must still invalidate the baseline.
    subject.state.providers.github = {
      ...subject.state.providers.github,
      account: {
        id: 'gh-user-99',
        name: 'Updated Name',
      },
    };

    const otherAccountLoaded = await loadConvergentProviderBaselineImpl.call(subject, 'github');
    assert.equal(otherAccountLoaded, null);
  });
});

test('stamps newly created upload resourceId on baseline before connection persists it', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const encryptionKey = await key();
    const subject = manager(storage, encryptionKey);
    subject.state.providers = {
      github: {
        provider: 'github',
        status: 'connected',
        account: { id: 'gh-user-42' },
        // Before the first upload completes, resourceId is still undefined on the connection.
        resourceId: undefined,
      },
    };
    const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);

    await saveConvergentProviderBaselineImpl.call(
      subject,
      { ...baselineRecord(state, NOW, 1), provider: 'github' as const },
      { resourceId: 'gist-new-99' },
    );

    // persistProviderVerification then copies runtime.resourceId onto the connection.
    subject.state.providers.github = {
      ...subject.state.providers.github,
      resourceId: 'gist-new-99',
    };

    const loaded = await loadConvergentProviderBaselineImpl.call(subject, 'github');
    assert.equal(loaded?.remoteVersion, 1);
  });
});

test('keeps provider baseline trusted when configuration keys are reordered on reconnect', async () => {
  await withFakeIndexedDb(async () => {
    const storage = new Map<string, unknown>();
    const encryptionKey = await key();
    const subject = manager(storage, encryptionKey);
    withProvider(subject, { bucket: 'same', region: 'same', nested: { a: 1, b: 2 } });
    const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);

    await saveConvergentProviderBaselineImpl.call(subject, baselineRecord(state, NOW, 6));

    // Reconnect with identical configuration in a different key order.
    withProvider(subject, { region: 'same', nested: { b: 2, a: 1 }, bucket: 'same' });

    const loaded = await loadConvergentProviderBaselineImpl.call(subject, 's3');
    assert.equal(loaded?.remoteVersion, 6);
  });
});
