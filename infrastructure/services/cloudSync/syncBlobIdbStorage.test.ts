import assert from 'node:assert/strict';
import test from 'node:test';

import {
  SYNC_STORAGE_KEYS,
  type CloudProvider,
  type MasterKeyConfig,
  type SyncPayload,
  type SyncSnapshotEntry,
} from '../../../domain/sync.ts';
import {
  FakeTransaction,
  installFakeIndexedDb,
} from '../../../application/state/testSupport/fakeIndexedDb.ts';
import {
  clearSyncBaseImpl,
  loadSyncBaseImpl,
  loadSyncSnapshotsImpl,
  saveSyncBaseImpl,
  saveSyncSnapshotsImpl,
  syncBaseKeyImpl,
  syncSnapshotsKeyImpl,
} from './syncAllStorageMethods.ts';
import { clearProviderMergeStateImpl } from './authMethods.ts';
import { reencryptSyncStorageImpl } from './convergentSyncStorageMethods.ts';
import {
  decryptLocalStorageValue,
  encryptLocalStorageValue,
} from './encryptedLocalStorage.ts';
import {
  SYNC_BLOB_IDB_STORE_NAME,
  commitSyncBaseline,
  idbGetSyncBlob,
  idbPutSyncBlob,
  idbPutSyncBlobIfAbsent,
  resetSyncBlobIdbForTests,
} from './syncBlobIdbStorage.ts';

const NOW = 1_700_000_000_000;

async function generateTestKey(): Promise<CryptoKey> {
  return crypto.subtle.generateKey(
    { name: 'AES-GCM', length: 256 },
    true,
    ['encrypt', 'decrypt'],
  );
}

function makePayload(hostId: string): SyncPayload {
  return {
    hosts: [
      {
        id: hostId,
        label: hostId,
        hostname: `${hostId}.example.com`,
        port: 22,
        username: 'root',
        tags: [],
        os: 'linux',
      },
    ],
    keys: [],
    snippets: [],
    customGroups: [],
    syncedAt: NOW,
  };
}

function makeSnapshot(id: string, provider?: CloudProvider): SyncSnapshotEntry {
  return {
    id,
    timestamp: NOW,
    ...(provider ? { provider } : {}),
    payload: makePayload(`host-${id}`),
  };
}

function createHarness(
  derivedKey: CryptoKey | null,
  options: {
    legacyStorage?: Map<string, unknown>;
    pluginProviders?: string[];
  } = {},
) {
  const legacyStorage = options.legacyStorage ?? new Map<string, unknown>();
  const savedToLocalStorage: string[] = [];
  const removedFromLocalStorage: string[] = [];
  const clearedAnchors: Array<CloudProvider | undefined> = [];

  const manager = {
    state: {
      unlockedKey: derivedKey ? { derivedKey } : null,
      providers: {} as Record<string, unknown>,
      masterKeyConfig: null as MasterKeyConfig | null,
    },
    loadFromStorage(key: string) {
      return legacyStorage.has(key) ? legacyStorage.get(key) : null;
    },
    saveToStorage(key: string, value: unknown) {
      savedToLocalStorage.push(key);
      legacyStorage.set(key, value);
      return true;
    },
    removeFromStorage(key: string) {
      removedFromLocalStorage.push(key);
      legacyStorage.delete(key);
    },
    syncBaseKey(provider?: CloudProvider) {
      return syncBaseKeyImpl.call(this, provider);
    },
    syncSnapshotsKey(provider?: CloudProvider) {
      return syncSnapshotsKeyImpl.call(this, provider);
    },
    convergentProviderBaselineKey(provider: CloudProvider) {
      return `${SYNC_STORAGE_KEYS.CONVERGENT_PROVIDER_BASELINE}_${provider}`;
    },
    listRegisteredPluginProviderIds() {
      return options.pluginProviders ?? [];
    },
    clearSyncAnchor(provider?: CloudProvider) {
      clearedAnchors.push(provider);
    },
  };

  return {
    manager,
    legacyStorage,
    savedToLocalStorage,
    removedFromLocalStorage,
    clearedAnchors,
  };
}

test('save and load round-trip sync base and snapshots via IndexedDB without touching localStorage', async () => {
  resetSyncBlobIdbForTests();
  const fakeIdb = installFakeIndexedDb();
  try {
    const key = await generateTestKey();
    const { manager, legacyStorage, savedToLocalStorage } = createHarness(key);

    const googlePayload = makePayload('google-host');
    const unsuffixedPayload = makePayload('default-host');
    const googleSnapshots = [makeSnapshot('snap-1', 'google'), makeSnapshot('snap-2', 'google')];

    await saveSyncBaseImpl.call(manager, googlePayload, 'google');
    await saveSyncBaseImpl.call(manager, unsuffixedPayload);
    await saveSyncSnapshotsImpl.call(manager, googleSnapshots, 'google');

    assert.deepEqual(savedToLocalStorage, []);
    assert.equal(legacyStorage.size, 0);

    const loadedGoogle = await loadSyncBaseImpl.call(manager, 'google');
    const loadedUnsuffixed = await loadSyncBaseImpl.call(manager);
    const loadedSnapshots = await loadSyncSnapshotsImpl.call(manager, 'google');

    assert.deepEqual(loadedGoogle, googlePayload);
    assert.deepEqual(loadedUnsuffixed, unsuffixedPayload);
    assert.deepEqual(loadedSnapshots, googleSnapshots);

    // Confirm ciphertext stored in IDB remains compatible with decryptLocalStorageValue.
    const rawGoogleCiphertext = await idbGetSyncBlob(manager.syncBaseKey('google'));
    assert.equal(typeof rawGoogleCiphertext, 'string');
    assert.deepEqual(await decryptLocalStorageValue(rawGoogleCiphertext!, key), googlePayload);
  } finally {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  }
});

test('load migrates legacy localStorage sync base and snapshots into IndexedDB and removes legacy keys', async () => {
  resetSyncBlobIdbForTests();
  const fakeIdb = installFakeIndexedDb();
  try {
    const key = await generateTestKey();
    const legacyBase = makePayload('legacy-google');
    const legacySnapshots = [makeSnapshot('legacy-snap', 'google')];
    const legacyBaseKey = syncBaseKeyImpl.call({}, 'google');
    const legacySnapshotsKey = syncSnapshotsKeyImpl.call({}, 'google');

    const legacyBaseCiphertext = await encryptLocalStorageValue(legacyBase, key);
    const legacySnapshotsCiphertext = await encryptLocalStorageValue(legacySnapshots, key);

    const legacyStorage = new Map<string, unknown>([
      [legacyBaseKey, legacyBaseCiphertext],
      [legacySnapshotsKey, legacySnapshotsCiphertext],
    ]);
    const { manager } = createHarness(key, { legacyStorage });

    const loadedBase = await loadSyncBaseImpl.call(manager, 'google');
    const loadedSnapshots = await loadSyncSnapshotsImpl.call(manager, 'google');

    assert.deepEqual(loadedBase, legacyBase);
    assert.deepEqual(loadedSnapshots, legacySnapshots);

    // Legacy localStorage keys are reclaimed after successful IDB migration.
    assert.equal(legacyStorage.has(legacyBaseKey), false);
    assert.equal(legacyStorage.has(legacySnapshotsKey), false);

    // Subsequent reads come directly from IndexedDB.
    assert.equal(await idbGetSyncBlob(legacyBaseKey), legacyBaseCiphertext);
    assert.equal(await idbGetSyncBlob(legacySnapshotsKey), legacySnapshotsCiphertext);
    assert.deepEqual(await loadSyncBaseImpl.call(manager, 'google'), legacyBase);
    assert.deepEqual(await loadSyncSnapshotsImpl.call(manager, 'google'), legacySnapshots);
  } finally {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  }
});

test('load keeps legacy localStorage copy intact if IndexedDB migration write fails', async () => {
  resetSyncBlobIdbForTests();
  const fakeIdb = installFakeIndexedDb();
  const originalWarn = console.warn;
  console.warn = () => {};
  try {
    const key = await generateTestKey();
    const legacyBase = makePayload('legacy-keep');
    const legacyBaseKey = syncBaseKeyImpl.call({}, 'google');
    const legacyCiphertext = await encryptLocalStorageValue(legacyBase, key);
    const legacyStorage = new Map<string, unknown>([[legacyBaseKey, legacyCiphertext]]);
    const { manager } = createHarness(key, { legacyStorage });

    // Let readonly get succeed, then fail readwrite migration transaction.
    const originalTx = fakeIdb.db.transaction.bind(fakeIdb.db);
    fakeIdb.db.transaction = (storeName: string, mode?: string) => {
      if (mode === 'readwrite') {
        return new FakeTransaction(fakeIdb.db, storeName, true);
      }
      return originalTx(storeName, mode);
    };

    const loaded = await loadSyncBaseImpl.call(manager, 'google');
    assert.deepEqual(loaded, legacyBase);
    assert.equal(legacyStorage.get(legacyBaseKey), legacyCiphertext);
  } finally {
    console.warn = originalWarn;
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  }
});

test('idbPutSyncBlobIfAbsent does not overwrite a newer IndexedDB record', async () => {
  resetSyncBlobIdbForTests();
  const fakeIdb = installFakeIndexedDb();
  try {
    await idbPutSyncBlob('netcatty_sync_base_payload_v1_google', 'newer-ciphertext');
    const inserted = await idbPutSyncBlobIfAbsent('netcatty_sync_base_payload_v1_google', 'stale-legacy');
    assert.equal(inserted, false);
    assert.equal(await idbGetSyncBlob('netcatty_sync_base_payload_v1_google'), 'newer-ciphertext');
  } finally {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  }
});

test('save removes pre-existing legacy localStorage keys after successful IndexedDB write', async () => {
  resetSyncBlobIdbForTests();
  const fakeIdb = installFakeIndexedDb();
  try {
    const key = await generateTestKey();
    const baseKey = syncBaseKeyImpl.call({}, 'google');
    const snapshotsKey = syncSnapshotsKeyImpl.call({}, 'google');
    const oldBase = makePayload('legacy-before-save');
    const newBase = makePayload('fresh-idb-base');
    const newSnapshots = [makeSnapshot('fresh-snap', 'google')];

    const legacyStorage = new Map<string, unknown>([
      [baseKey, await encryptLocalStorageValue(oldBase, key)],
      [snapshotsKey, await encryptLocalStorageValue([makeSnapshot('old-snap', 'google')], key)],
    ]);
    const { manager, savedToLocalStorage } = createHarness(key, { legacyStorage });

    await saveSyncBaseImpl.call(manager, newBase, 'google');
    assert.equal(legacyStorage.has(baseKey), false);
    assert.equal(legacyStorage.has(snapshotsKey), false);
    assert.deepEqual(savedToLocalStorage, []);
    assert.deepEqual(await loadSyncBaseImpl.call(manager, 'google'), newBase);

    // Also test direct saveSyncSnapshotsImpl cleanup of an unmigrated legacy key.
    legacyStorage.set(snapshotsKey, 'stale-legacy-snapshots');
    await saveSyncSnapshotsImpl.call(manager, newSnapshots, 'google');
    assert.equal(legacyStorage.has(snapshotsKey), false);
    assert.deepEqual(await loadSyncSnapshotsImpl.call(manager, 'google'), newSnapshots);
  } finally {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  }
});

test('a read racing a new IndexedDB baseline returns the winner and preserves the legacy copy', async () => {
  resetSyncBlobIdbForTests();
  const fake = installFakeIndexedDb();
  try {
    const key = await generateTestKey();
    const { manager, legacyStorage } = createHarness(key);
    const baseKey = manager.syncBaseKey('google');
    const old = await encryptLocalStorageValue(makePayload('old'), key);
    const winner = makePayload('winner');
    const winnerCiphertext = await encryptLocalStorageValue(winner, key);
    legacyStorage.set(baseKey, old);
    const load = manager.loadFromStorage;
    manager.loadFromStorage = k => {
      manager.loadFromStorage = load;
      void idbPutSyncBlob(k, winnerCiphertext);
      return load(k);
    };
    assert.deepEqual(await loadSyncBaseImpl.call(manager, 'google'), winner);
    assert.equal(legacyStorage.get(baseKey), old);
    assert.equal(await idbGetSyncBlob(baseKey), winnerCiphertext);
  } finally {
    fake.restore();
    resetSyncBlobIdbForTests();
  }
});

test('replacing or clearing a legacy record during a migration cannot resurrect the old record', async () => {
  resetSyncBlobIdbForTests();
  const fake = installFakeIndexedDb();
  try {
    const key = await generateTestKey();
    const { manager, legacyStorage } = createHarness(key);
    const historyKey = manager.syncSnapshotsKey('google');
    const old = await encryptLocalStorageValue([makeSnapshot('old')], key);
    const updated = [makeSnapshot('updated')];
    for (const replacement of [await encryptLocalStorageValue(updated, key), null]) {
      legacyStorage.set(historyKey, old);
      const load = manager.loadFromStorage;
      manager.loadFromStorage = k => {
        manager.loadFromStorage = load;
        const value = load(k);
        if (replacement === null) legacyStorage.delete(k);
        else legacyStorage.set(k, replacement);
        return value;
      };
      assert.deepEqual(await loadSyncSnapshotsImpl.call(manager, 'google'), replacement === null ? [] : updated);
      assert.equal(await idbGetSyncBlob(historyKey), null);
      assert.equal(legacyStorage.get(historyKey) ?? null, replacement);
    }
  } finally {
    fake.restore();
    resetSyncBlobIdbForTests();
  }
});

test('a baseline save preserves unreadable recovery history and retries from the intact baseline', async () => {
  resetSyncBlobIdbForTests();
  const fake = installFakeIndexedDb();
  try {
    const key = await generateTestKey();
    const { manager } = createHarness(key);
    const baseKey = manager.syncBaseKey('google');
    const historyKey = manager.syncSnapshotsKey('google');
    const baseline = makePayload('original');
    await saveSyncBaseImpl.call(manager, baseline, 'google');
    const baseCiphertext = await idbGetSyncBlob(baseKey);
    const oldHistory = [makeSnapshot('recovery', 'google')];
    const wrongKey = await generateTestKey();
    const unreadable = await encryptLocalStorageValue(oldHistory, wrongKey);
    await idbPutSyncBlob(historyKey, unreadable);

    await assert.rejects(() => saveSyncBaseImpl.call(manager, makePayload('next'), 'google'));
    assert.equal(await idbGetSyncBlob(baseKey), baseCiphertext);
    assert.equal(await idbGetSyncBlob(historyKey), unreadable);

    await idbPutSyncBlob(historyKey, await encryptLocalStorageValue(oldHistory, key));
    await saveSyncBaseImpl.call(manager, makePayload('next'), 'google');
    const snapshots = await loadSyncSnapshotsImpl.call(manager, 'google');
    assert.deepEqual(snapshots.map(entry => entry.payload), [baseline, oldHistory[0].payload]);
  } finally {
    fake.restore();
    resetSyncBlobIdbForTests();
  }
});

test('a competing snapshot update prevents either half of a stale baseline save from committing', async () => {
  resetSyncBlobIdbForTests();
  const fake = installFakeIndexedDb();
  try {
    await idbPutSyncBlob('baseline', 'previous');
    await idbPutSyncBlob('snapshots', 'other-window-history');
    await assert.rejects(() => commitSyncBaseline([
      { key: 'baseline', expected: 'previous', value: 'next' },
      { key: 'snapshots', expected: 'old-history', value: 'stale-history' },
    ], () => {}), /changed during save/);
    assert.equal(await idbGetSyncBlob('baseline'), 'previous');
    assert.equal(await idbGetSyncBlob('snapshots'), 'other-window-history');
  } finally {
    fake.restore();
    resetSyncBlobIdbForTests();
  }
});

test('save fails clearly when IndexedDB is unavailable or rejects writes and keeps legacy key intact', async () => {
  const originalIndexedDb = (globalThis as { indexedDB?: IDBFactory }).indexedDB;
  const originalWarn = console.warn;
  console.warn = () => {};
  try {
    const key = await generateTestKey();
    const baseKey = syncBaseKeyImpl.call({}, 'google');
    const snapshotsKey = syncSnapshotsKeyImpl.call({}, 'google');

    // Case 1: IndexedDB completely unavailable.
    resetSyncBlobIdbForTests();
    delete (globalThis as { indexedDB?: IDBFactory }).indexedDB;
    const legacyBase = await encryptLocalStorageValue(makePayload('existing-legacy-base'), key);
    const legacyHistory = await encryptLocalStorageValue([makeSnapshot('existing-legacy-snapshot')], key);
    const legacyStorage = new Map<string, unknown>([
      [baseKey, legacyBase],
      [snapshotsKey, legacyHistory],
    ]);
    const { manager, savedToLocalStorage } = createHarness(key, { legacyStorage });

    await assert.rejects(
      () => saveSyncBaseImpl.call(manager, makePayload('new-base'), 'google'),
      /Unable to persist local sync baseline in IndexedDB: IndexedDB is unavailable/,
    );
    await assert.rejects(
      () => saveSyncSnapshotsImpl.call(manager, [makeSnapshot('s1', 'google')], 'google'),
      /Unable to persist local sync snapshots in IndexedDB: IndexedDB is unavailable/,
    );
    assert.deepEqual(savedToLocalStorage, []);
    assert.equal(legacyStorage.get(baseKey), legacyBase);
    assert.equal(legacyStorage.get(snapshotsKey), legacyHistory);

    // Case 2: IndexedDB transaction fails during write.
    resetSyncBlobIdbForTests();
    const fakeIdb = installFakeIndexedDb();
    try {
      const originalTx = fakeIdb.db.transaction.bind(fakeIdb.db);
      fakeIdb.db.transaction = (storeName: string, mode?: string) => {
        if (mode === 'readwrite') {
          return new FakeTransaction(fakeIdb.db, storeName, true);
        }
        return originalTx(storeName, mode);
      };

      await assert.rejects(
        () => saveSyncBaseImpl.call(manager, makePayload('tx-fail'), 'google'),
        /Unable to persist local sync baseline in IndexedDB/,
      );
      assert.equal(legacyStorage.get(baseKey), legacyBase);
    } finally {
      resetSyncBlobIdbForTests();
      fakeIdb.restore();
    }
  } finally {
    console.warn = originalWarn;
    resetSyncBlobIdbForTests();
    (globalThis as { indexedDB?: IDBFactory }).indexedDB = originalIndexedDb;
  }
});

test('clearSyncBase removes IndexedDB records and legacy keys for provider-suffixed and unsuffixed names', async () => {
  resetSyncBlobIdbForTests();
  const fakeIdb = installFakeIndexedDb();
  try {
    const key = await generateTestKey();
    const pluginProvider = 'plugin:com.example.sync:vault' as CloudProvider;
    const legacyStorage = new Map<string, unknown>();
    const { manager } = createHarness(key, {
      legacyStorage,
      pluginProviders: [pluginProvider],
    });

    const providers: Array<CloudProvider | undefined> = [
      undefined,
      'github',
      'google',
      'onedrive',
      'webdav',
      's3',
      pluginProvider,
    ];

    for (const provider of providers) {
      const baseKey = manager.syncBaseKey(provider);
      const snapshotsKey = manager.syncSnapshotsKey(provider);
      await idbPutSyncBlob(baseKey, await encryptLocalStorageValue(makePayload(`idb-${provider ?? 'root'}`), key));
      await idbPutSyncBlob(snapshotsKey, await encryptLocalStorageValue([makeSnapshot(`snap-${provider ?? 'root'}`, provider)], key));
      legacyStorage.set(baseKey, 'leftover-legacy-base');
      legacyStorage.set(snapshotsKey, 'leftover-legacy-snapshots');
    }

    await clearSyncBaseImpl.call(manager);

    assert.deepEqual(fakeIdb.db.dumpStore(SYNC_BLOB_IDB_STORE_NAME), []);
    for (const provider of providers) {
      assert.equal(legacyStorage.has(manager.syncBaseKey(provider)), false);
      assert.equal(legacyStorage.has(manager.syncSnapshotsKey(provider)), false);
      assert.equal(await loadSyncBaseImpl.call(manager, provider), null);
      assert.deepEqual(await loadSyncSnapshotsImpl.call(manager, provider), []);
    }
  } finally {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  }
});

test('unawaited clearSyncBase and clearProviderMergeState serialize before subsequent IDB reads', async () => {
  resetSyncBlobIdbForTests();
  const fakeIdb = installFakeIndexedDb();
  try {
    const key = await generateTestKey();
    const legacyStorage = new Map<string, unknown>();
    const { manager } = createHarness(key, { legacyStorage });

    await saveSyncBaseImpl.call(manager, makePayload('google-host'), 'google');
    await saveSyncBaseImpl.call(manager, makePayload('github-host'), 'github');

    // Clear only google via clearProviderMergeStateImpl without awaiting first.
    void clearProviderMergeStateImpl.call(manager, 'google');
    assert.equal(await loadSyncBaseImpl.call(manager, 'google'), null);
    assert.deepEqual(await loadSyncBaseImpl.call(manager, 'github'), makePayload('github-host'));

    // Clear all without awaiting; immediate read must still observe deletion.
    void clearSyncBaseImpl.call(manager);
    assert.equal(await loadSyncBaseImpl.call(manager, 'github'), null);
  } finally {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  }
});

test('reencryptSyncStorage rotates IDB sync bases and snapshots, migrates legacy keys, and rolls back on failure', async () => {
  resetSyncBlobIdbForTests();
  const fakeIdb = installFakeIndexedDb();
  try {
    const oldKey = await generateTestKey();
    const newKey = await generateTestKey();
    const oldConfig: MasterKeyConfig = {
      verificationHash: 'old',
      salt: 'old-salt',
      kdf: 'PBKDF2',
      createdAt: NOW,
    };
    const newConfig: MasterKeyConfig = {
      ...oldConfig,
      verificationHash: 'new',
      salt: 'new-salt',
    };

    const legacyStorage = new Map<string, unknown>([
      [SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG, oldConfig],
    ]);
    const { manager } = createHarness(oldKey, { legacyStorage });

    const unsuffixedBaseKey = manager.syncBaseKey();
    const googleBaseKey = manager.syncBaseKey('google');
    const googleSnapshotsKey = manager.syncSnapshotsKey('google');
    const githubLegacyBaseKey = manager.syncBaseKey('github');

    const unsuffixedOriginal = await encryptLocalStorageValue(makePayload('root-base'), oldKey);
    const googleBaseOriginal = await encryptLocalStorageValue(makePayload('google-base'), oldKey);
    const googleSnapshotsOriginal = await encryptLocalStorageValue([makeSnapshot('s1', 'google')], oldKey);
    const githubLegacyOriginal = await encryptLocalStorageValue(makePayload('github-legacy'), oldKey);

    await idbPutSyncBlob(unsuffixedBaseKey, unsuffixedOriginal);
    await idbPutSyncBlob(googleBaseKey, googleBaseOriginal);
    await idbPutSyncBlob(googleSnapshotsKey, googleSnapshotsOriginal);
    legacyStorage.set(githubLegacyBaseKey, githubLegacyOriginal);

    // 1. Simulate failure committing MASTER_KEY_CONFIG -> verify full IDB + legacy rollback.
    let failConfigOnce = true;
    const origSave = manager.saveToStorage.bind(manager);
    manager.saveToStorage = (storageKey: string, value: unknown) => {
      if (storageKey === SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG && failConfigOnce) {
        failConfigOnce = false;
        return false;
      }
      return origSave(storageKey, value);
    };

    await assert.rejects(
      () => reencryptSyncStorageImpl.call(manager, oldKey, newKey, newConfig),
      /Unable to persist the new master key configuration/,
    );

    assert.equal(await idbGetSyncBlob(unsuffixedBaseKey), unsuffixedOriginal);
    assert.equal(await idbGetSyncBlob(googleBaseKey), googleBaseOriginal);
    assert.equal(await idbGetSyncBlob(googleSnapshotsKey), googleSnapshotsOriginal);
    assert.equal(await idbGetSyncBlob(githubLegacyBaseKey), null);
    assert.equal(legacyStorage.get(githubLegacyBaseKey), githubLegacyOriginal);
    assert.deepEqual(legacyStorage.get(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG), oldConfig);

    // 2. Retry rotation -> succeeds, re-encrypts IDB copies, migrates legacy copy & removes legacy key.
    await reencryptSyncStorageImpl.call(manager, oldKey, newKey, newConfig);

    assert.deepEqual(legacyStorage.get(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG), newConfig);
    assert.equal(legacyStorage.has(githubLegacyBaseKey), false);

    for (const [k, expected] of [
      [unsuffixedBaseKey, makePayload('root-base')],
      [googleBaseKey, makePayload('google-base')],
      [googleSnapshotsKey, [makeSnapshot('s1', 'google')]],
      [githubLegacyBaseKey, makePayload('github-legacy')],
    ] as const) {
      const rotated = await idbGetSyncBlob(k);
      assert.equal(typeof rotated, 'string');
      assert.deepEqual(await decryptLocalStorageValue(rotated!, newKey), expected);
      await assert.rejects(() => decryptLocalStorageValue(rotated!, oldKey));
    }
  } finally {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  }
});
