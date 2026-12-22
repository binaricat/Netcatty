import test from 'node:test';
import assert from 'node:assert/strict';
import { installFakeIndexedDb } from '../../../application/state/testSupport/fakeIndexedDb.ts';
import { createConvergentSyncStateFromPayload } from '../../../domain/convergentSync/index.ts';
import { SYNC_STORAGE_KEYS, type ConvergentProviderBaselineV2, type MasterKeyConfig, type SyncPayload } from '../../../domain/sync.ts';
import { encryptLocalStorageValue } from './encryptedLocalStorage.ts';
import { clearSyncBaseImpl } from './syncAllStorageMethods.ts';
import { clearProviderMergeStateImpl } from './authMethods.ts';
import {
  CONVERGENT_BASELINE_CONTENT_KEY_PREFIX,
  clearConvergentSyncStorageImpl,
  convergentProviderBaselineKeyImpl,
  loadConvergentProviderBaselineImpl,
  reencryptSyncStorageImpl,
  saveConvergentProviderBaselineImpl,
} from './convergentSyncStorageMethods.ts';
import {
  idbGetSyncBlob,
  idbListSyncBlobKeysByPrefix,
  idbPutSyncBlob,
  resetSyncBlobIdbForTests,
} from './syncBlobIdbStorage.ts';

function samplePayload(hostId: string, syncedAt = 1000): SyncPayload {
  return {
    hosts: [{
      id: hostId,
      label: hostId,
      hostname: `${hostId}.example.com`,
      port: 22,
      username: 'root',
      tags: [],
      os: 'linux',
    }],
    keys: [],
    identities: [],
    proxyProfiles: [],
    snippets: [],
    customGroups: [],
    snippetPackages: [],
    portForwardingRules: [],
    groupConfigs: [],
    settings: undefined,
    syncedAt,
  };
}

async function generateAesKey(): Promise<CryptoKey> {
  return globalThis.crypto.subtle.generateKey(
    { name: 'AES-GCM', length: 256 },
    true,
    ['encrypt', 'decrypt'],
  );
}

function makeManager(key: CryptoKey, kvStore = new Map<string, unknown>()) {
  const initialConfig = { salt: 's1', kdf: 'PBKDF2', kdfIterations: 1, createdAt: 1, verificationHash: 'v1' } satisfies MasterKeyConfig;
  if (!kvStore.has(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG)) {
    kvStore.set(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG, initialConfig);
  }
  return {
    state: {
      securityState: 'UNLOCKED',
      unlockedKey: { derivedKey: key },
      masterKeyConfig: initialConfig,
      providers: {
        google: { provider: 'google', status: 'connected', account: { id: 'g-1' }, resourceId: 'r-g' },
        onedrive: { provider: 'onedrive', status: 'connected', account: { id: 'o-1' }, resourceId: 'r-o' },
        webdav: { provider: 'webdav', status: 'connected', config: { endpoint: 'https://dav.example' } },
      },
    },
    loadFromStorage: (k: string) => kvStore.get(k) ?? null,
    saveToStorage: (k: string, v: unknown) => { kvStore.set(k, v); return true; },
    removeFromStorage: (k: string) => { kvStore.delete(k); },
    clearSyncAnchor: () => {},
    syncBaseKey: (p?: string) => (p ? `netcatty_sync_base_payload_v1_${p}` : 'netcatty_sync_base_payload_v1'),
    syncSnapshotsKey: (p?: string) => (p ? `netcatty_sync_snapshots_v1_${p}` : 'netcatty_sync_snapshots_v1'),
    convergentProviderBaselineKey: convergentProviderBaselineKeyImpl,
  };
}

test('multiple providers sharing identical convergent baseline state share a single IndexedDB content blob and prune on update/disconnect', async (t) => {
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const key = await generateAesKey();
  const manager = makeManager(key);
  const payload1 = samplePayload('host-1', 1000);
  const state1 = createConvergentSyncStateFromPayload(payload1, 'dev-1', 1000);

  for (const [idx, provider] of (['google', 'onedrive', 'webdav'] as const).entries()) {
    const baseline: ConvergentProviderBaselineV2 = {
      schemaVersion: 2,
      provider,
      remoteVersion: idx + 1,
      remoteUpdatedAt: 1000 + idx,
      remoteDeviceId: `device-${idx}`,
      // A provider that retries later has a new upload timestamp.
      materializedPayload: { ...payload1, syncedAt: 1000 + idx },
      state: state1,
    };
    await saveConvergentProviderBaselineImpl.call(manager as never, baseline);
  }

  // Only ONE shared content blob should exist for all 3 providers.
  const contentKeysAfterFirstSave = await idbListSyncBlobKeysByPrefix(CONVERGENT_BASELINE_CONTENT_KEY_PREFIX);
  assert.equal(contentKeysAfterFirstSave.length, 1, '3 identical providers must share 1 content blob');

  // Each provider loads back its own metadata plus the shared payload/state.
  const loadedGoogle = await loadConvergentProviderBaselineImpl.call(manager as never, 'google');
  const loadedOneDrive = await loadConvergentProviderBaselineImpl.call(manager as never, 'onedrive');
  const loadedWebDav = await loadConvergentProviderBaselineImpl.call(manager as never, 'webdav');
  assert.equal(loadedGoogle?.remoteVersion, 1);
  assert.equal(loadedGoogle?.remoteDeviceId, 'device-0');
  assert.equal(loadedWebDav?.remoteDeviceId, 'device-2');
  assert.equal(loadedOneDrive?.remoteVersion, 2);
  assert.equal(loadedWebDav?.remoteVersion, 3);
  assert.equal(loadedGoogle?.materializedPayload.syncedAt, 1000);
  assert.equal(loadedOneDrive?.materializedPayload.syncedAt, 1001);
  assert.equal(loadedWebDav?.materializedPayload.syncedAt, 1002);
  assert.deepEqual(loadedWebDav?.materializedPayload.hosts, payload1.hosts);

  // Update all 3 providers to a new payload: old content blob must be pruned.
  const payload2 = samplePayload('host-2', 2000);
  const state2 = createConvergentSyncStateFromPayload(payload2, 'dev-1', 2000);
  for (const provider of ['google', 'onedrive', 'webdav'] as const) {
    await saveConvergentProviderBaselineImpl.call(manager as never, {
      schemaVersion: 2,
      provider,
      remoteVersion: 10,
      remoteUpdatedAt: 2000,
      remoteDeviceId: 'device-1',
      materializedPayload: payload2,
      state: state2,
    });
  }
  const contentKeysAfterUpdate = await idbListSyncBlobKeysByPrefix(CONVERGENT_BASELINE_CONTENT_KEY_PREFIX);
  assert.equal(contentKeysAfterUpdate.length, 1, 'old unreferenced content blob must be garbage-collected');
  assert.notEqual(contentKeysAfterUpdate[0], contentKeysAfterFirstSave[0]);

  // Clearing one provider preserves the shared blob for the remaining two.
  await clearProviderMergeStateImpl.call(manager as never, 'google');
  assert.equal((await idbListSyncBlobKeysByPrefix(CONVERGENT_BASELINE_CONTENT_KEY_PREFIX)).length, 1);
  assert.equal((await loadConvergentProviderBaselineImpl.call(manager as never, 'onedrive'))?.materializedPayload.hosts[0].id, 'host-2');

  // Clearing the remaining providers prunes the shared blob completely.
  await clearProviderMergeStateImpl.call(manager as never, 'onedrive');
  await clearProviderMergeStateImpl.call(manager as never, 'webdav');
  assert.equal((await idbListSyncBlobKeysByPrefix(CONVERGENT_BASELINE_CONTENT_KEY_PREFIX)).length, 0);
});

test('reencryptSyncStorageImpl rotates master key for shared convergent baseline content blobs and clearConvergentSyncStorageImpl removes them', async (t) => {
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const oldKey = await generateAesKey();
  const newKey = await generateAesKey();
  const store = new Map<string, unknown>();
  const manager = makeManager(oldKey, store);
  const staleWindow = makeManager(oldKey, store);
  const payload1 = samplePayload('rotated-host', 1500);
  const state1 = createConvergentSyncStateFromPayload(payload1, 'dev-1', 1500);

  for (const provider of ['google', 'webdav'] as const) {
    await saveConvergentProviderBaselineImpl.call(manager as never, {
      schemaVersion: 2,
      provider,
      remoteVersion: 4,
      remoteUpdatedAt: 1500,
      remoteDeviceId: 'device-1',
      materializedPayload: payload1,
      state: state1,
    });
  }

  const newConfig = { salt: 's2', kdf: 'PBKDF2', kdfIterations: 1, createdAt: 1, verificationHash: 'v2' } satisfies MasterKeyConfig;
  const save = manager.saveToStorage;
  manager.saveToStorage = (key, value) => key === SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG ? false : save(key, value);
  await assert.rejects(reencryptSyncStorageImpl.call(manager as never, oldKey, newKey, newConfig), /persist/);
  manager.saveToStorage = save;
  for (const provider of ['google', 'webdav'] as const) {
    assert.equal((await loadConvergentProviderBaselineImpl.call(manager as never, provider))?.remoteVersion, 4);
  }
  // Disconnecting one account while the config write fails must neither
  // revive that account nor prevent restoration of the surviving provider.
  let disconnect: Promise<void> | undefined;
  manager.saveToStorage = (key, value) => {
    if (key === SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG && value === newConfig) {
      disconnect = clearProviderMergeStateImpl.call(manager as never, 'google');
      return false;
    }
    return save(key, value);
  };
  await assert.rejects(reencryptSyncStorageImpl.call(manager as never, oldKey, newKey, newConfig), /persist/);
  await disconnect;
  manager.saveToStorage = save;
  assert.equal(await loadConvergentProviderBaselineImpl.call(manager as never, 'google'), null);
  assert.equal((await loadConvergentProviderBaselineImpl.call(manager as never, 'webdav'))?.remoteVersion, 4);
  await saveConvergentProviderBaselineImpl.call(manager as never, {
    schemaVersion: 2, provider: 'google', remoteVersion: 4,
    remoteUpdatedAt: 1500, remoteDeviceId: 'device-1', materializedPayload: payload1, state: state1,
  });
  await reencryptSyncStorageImpl.call(manager as never, oldKey, newKey, newConfig);
  manager.state.unlockedKey = { derivedKey: newKey };
  manager.state.masterKeyConfig = newConfig;

  // The other renderer has not processed the storage event yet.
  await assert.rejects(saveConvergentProviderBaselineImpl.call(staleWindow as never, {
    schemaVersion: 2, provider: 'google', remoteVersion: 5,
    remoteUpdatedAt: 1500, remoteDeviceId: 'device-1',
    materializedPayload: payload1, state: state1,
  }), /Master key changed/);

  assert.equal((await idbListSyncBlobKeysByPrefix(CONVERGENT_BASELINE_CONTENT_KEY_PREFIX)).length, 1);
  const loadedWebDav = await loadConvergentProviderBaselineImpl.call(manager as never, 'webdav');
  assert.equal(loadedWebDav?.materializedPayload.hosts[0].id, 'rotated-host');

  await clearConvergentSyncStorageImpl.call(manager as never, true);
  assert.equal((await idbListSyncBlobKeysByPrefix(CONVERGENT_BASELINE_CONTENT_KEY_PREFIX)).length, 0);
});

test('loadConvergentProviderBaselineImpl remains backward-compatible with legacy inline encrypted baselines', async (t) => {
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });

  const key = await generateAesKey();
  const manager = makeManager(key);
  const payload1 = samplePayload('legacy-inline-host', 1200);
  const state1 = createConvergentSyncStateFromPayload(payload1, 'dev-1', 1200);
  const legacyInline: ConvergentProviderBaselineV2 = {
    schemaVersion: 2,
    provider: 'webdav',
    remoteVersion: 5,
    remoteUpdatedAt: 1200,
    remoteDeviceId: 'device-1',
    materializedPayload: payload1,
    state: state1,
  };

  // Write legacy inline ciphertext directly (pre-dedup format) alongside valid identity.
  await saveConvergentProviderBaselineImpl.call(manager as never, legacyInline);
  const baselineKey = manager.convergentProviderBaselineKey('webdav');
  await idbPutSyncBlob(baselineKey, await encryptLocalStorageValue(legacyInline, key));
  assert.ok((await idbGetSyncBlob(baselineKey)) !== null);

  const loaded = await loadConvergentProviderBaselineImpl.call(manager as never, 'webdav');
  assert.equal(loaded?.remoteVersion, 5);
  assert.equal(loaded?.materializedPayload.hosts[0].id, 'legacy-inline-host');
});

test('recovers an older-client key rotation before saving or rotating a shared baseline again', async (t) => {
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });
  const obsoleteKey = await generateAesKey();
  const currentKey = await generateAesKey();
  const nextKey = await generateAesKey();
  const storage = new Map<string, unknown>();
  const manager = makeManager(obsoleteKey, storage);
  const payload = samplePayload('recovered');
  const baseline: ConvergentProviderBaselineV2 = {
    schemaVersion: 2, provider: 'webdav', remoteVersion: 4,
    remoteUpdatedAt: 1000, remoteDeviceId: 'device-1', materializedPayload: payload,
    state: createConvergentSyncStateFromPayload(payload, 'dev-1', 1000),
  };
  const storageKey = manager.convergentProviderBaselineKey('webdav');
  await saveConvergentProviderBaselineImpl.call(manager as never, baseline);
  manager.state.unlockedKey = { derivedKey: currentKey };
  storage.set(storageKey, await encryptLocalStorageValue(baseline, currentKey));
  assert.equal((await loadConvergentProviderBaselineImpl.call(manager as never, 'webdav'))?.remoteVersion, 4);
  await saveConvergentProviderBaselineImpl.call(manager as never, baseline);
  assert.equal((await loadConvergentProviderBaselineImpl.call(manager as never, 'webdav'))?.remoteVersion, 4);

  // Another rollback rotates the password before the new client reads the ref.
  const config = { salt: 's2', kdf: 'PBKDF2', kdfIterations: 1, createdAt: 1, verificationHash: 'v2' } satisfies MasterKeyConfig;
  manager.state.unlockedKey = { derivedKey: nextKey };
  storage.set(storageKey, await encryptLocalStorageValue(baseline, nextKey));
  await reencryptSyncStorageImpl.call(manager as never, nextKey, obsoleteKey, config);
  assert.deepEqual(await idbListSyncBlobKeysByPrefix(CONVERGENT_BASELINE_CONTENT_KEY_PREFIX), []);
  manager.state.unlockedKey = { derivedKey: obsoleteKey };
  assert.equal((await loadConvergentProviderBaselineImpl.call(manager as never, 'webdav'))?.remoteVersion, 4);
});

test('a shared save preserves a newer legacy baseline until the next merge', async (t) => {
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });
  const key = await generateAesKey();
  const manager = makeManager(key);
  const payload = samplePayload('newer-legacy');
  const baseline: ConvergentProviderBaselineV2 = {
    schemaVersion: 2, provider: 'webdav', remoteVersion: 7,
    remoteUpdatedAt: 1000, remoteDeviceId: 'device-1', materializedPayload: payload,
    state: createConvergentSyncStateFromPayload(payload, 'dev-1', 1000),
  };
  const storageKey = manager.convergentProviderBaselineKey('webdav');
  manager.saveToStorage(storageKey, await encryptLocalStorageValue({ ...baseline, remoteVersion: 8 }, key));
  await saveConvergentProviderBaselineImpl.call(manager as never, baseline);
  assert.equal((await loadConvergentProviderBaselineImpl.call(manager as never, 'webdav'))?.remoteVersion, 8);
  assert.equal(manager.loadFromStorage(storageKey), null);
  assert.deepEqual(await idbListSyncBlobKeysByPrefix(CONVERGENT_BASELINE_CONTENT_KEY_PREFIX), []);
  assert.equal((await loadConvergentProviderBaselineImpl.call(manager as never, 'webdav'))?.remoteVersion, 8);
});

test('shared baseline reads verify content binding and local reset reclaims shared blobs', async (t) => {
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });
  const manager = makeManager(await generateAesKey());
  for (const provider of ['webdav', 'google'] as const) {
    const payload = samplePayload(provider);
    await saveConvergentProviderBaselineImpl.call(manager as never, {
      schemaVersion: 2, provider, remoteVersion: 1,
      remoteUpdatedAt: 1000, remoteDeviceId: 'device-1', materializedPayload: payload,
      state: createConvergentSyncStateFromPayload(payload, 'dev-1', 1000),
    });
  }
  const key = manager.convergentProviderBaselineKey('google');
  const original = (await idbGetSyncBlob(key))!;
  const google = JSON.parse(original);
  const webdav = JSON.parse((await idbGetSyncBlob(manager.convergentProviderBaselineKey('webdav')))!);
  await idbPutSyncBlob(key, JSON.stringify({ ...google, contentHash: webdav.contentHash }));
  await assert.rejects(loadConvergentProviderBaselineImpl.call(manager as never, 'google'), /content mismatch/);
  await idbPutSyncBlob(key, original);
  const prefix = CONVERGENT_BASELINE_CONTENT_KEY_PREFIX;
  await idbPutSyncBlob(prefix + google.contentHash, (await idbGetSyncBlob(prefix + webdav.contentHash))!);
  await assert.rejects(loadConvergentProviderBaselineImpl.call(manager as never, 'google'), /content mismatch/);
  await clearSyncBaseImpl.call(manager as never);
  assert.deepEqual(await idbListSyncBlobKeysByPrefix(prefix), []);
});

test('a queued save cannot replace shared ciphertext after the master key changes', async (t) => {
  const fakeIdb = installFakeIndexedDb();
  t.after(() => {
    resetSyncBlobIdbForTests();
    fakeIdb.restore();
  });
  const key = await generateAesKey();
  const staleKey = await generateAesKey();
  const manager = makeManager(key);
  const payload = samplePayload('shared');
  const baseline: ConvergentProviderBaselineV2 = {
    schemaVersion: 2, provider: 'webdav', remoteVersion: 1,
    remoteUpdatedAt: 1000, remoteDeviceId: 'device-1', materializedPayload: payload,
    state: createConvergentSyncStateFromPayload(payload, 'dev-1', 1000),
  };
  await saveConvergentProviderBaselineImpl.call(manager as never, baseline);
  // A peer has rewritten content but has not published the new config yet.
  if (globalThis.navigator?.locks) {
    await navigator.locks.request('netcatty:baseline-key', async () => {
      await assert.rejects(saveConvergentProviderBaselineImpl.call(manager as never, baseline), /busy/);
    });
  }
  manager.state.unlockedKey = { derivedKey: staleKey };
  const pending = saveConvergentProviderBaselineImpl.call(manager as never, { ...baseline, provider: 'google' });
  manager.state.unlockedKey = { derivedKey: key };
  await assert.rejects(pending, /Master key changed/);
  assert.equal((await loadConvergentProviderBaselineImpl.call(manager as never, 'webdav'))?.remoteVersion, 1);
});
