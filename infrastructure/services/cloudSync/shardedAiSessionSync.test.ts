import assert from 'node:assert/strict';
import test from 'node:test';

import {
  createConvergentSyncStateFromPayload,
  withConvergentSyncEnvelope,
} from '../../../domain/convergentSync';
import type { SyncPayload, SyncedFile } from '../../../domain/sync';
import type { AISession } from '../../ai/types';
import { EncryptionService } from '../EncryptionService';
import type { CloudAdapter } from '../adapters';
import {
  clearStretchedKeyFingerprintCache,
  computeScopedShardKey,
  computeSessionContentHash,
  hasCachedStretchedKeyFingerprint,
  hydrateShardedSyncPayload,
  prepareShardedSyncPayload,
} from './shardedAiSessionSync';
import { lockImpl } from './stateAndSecurityMethods';

const MASTER_PASSWORD = 'correct-horse-battery-staple';

function makeSession(id: string, text: string, updatedAt: number): AISession {
  return {
    id,
    title: `Chat ${id}`,
    agentId: 'catty',
    scope: { type: 'global' },
    messages: [
      {
        id: `${id}-m1`,
        role: 'user',
        content: text,
        timestamp: updatedAt,
      },
    ],
    createdAt: updatedAt - 1000,
    updatedAt,
  };
}

function makeBasePayload(aiSessions: AISession[], syncedAt = 10_000): SyncPayload {
  return {
    hosts: [],
    keys: [],
    identities: [],
    snippets: [],
    customGroups: [],
    portForwardingRules: [],
    knownHosts: [],
    aiSessions,
    syncedAt,
  };
}

function createInMemoryShardAdapter(backingShards = new Map<string, SyncedFile>()) {
  const stats = { existsCalls: 0, putCalls: 0, getCalls: 0 };
  const adapter: CloudAdapter = {
    isAuthenticated: true,
    accountInfo: { id: 's3-test', name: 'Test S3' },
    resourceId: 'netcatty-vault.json',
    signOut() {},
    async initializeSync() {
      return 'netcatty-vault.json';
    },
    async upload() {
      return 'netcatty-vault.json';
    },
    async download() {
      return null;
    },
    async deleteSync() {},
    getTokens() {
      return null;
    },
    async shardExists(hash: string) {
      stats.existsCalls += 1;
      return backingShards.has(hash);
    },
    async putShard(hash: string, syncedFile: SyncedFile) {
      stats.putCalls += 1;
      backingShards.set(hash, syncedFile);
    },
    async getShard(hash: string) {
      stats.getCalls += 1;
      return backingShards.get(hash) ?? null;
    },
  };
  return { adapter, backingShards, stats };
}

test('incremental upload writes only changed session shards and bumps convergent meta to syncSchemaVersion 3', async () => {
  const { adapter, backingShards, stats } = createInMemoryShardAdapter();

  const s1 = makeSession('s1', 'hello one', 1000);
  const s2 = makeSession('s2', 'hello two', 2000);
  const s3 = makeSession('s3', 'hello three', 3000);

  const initialState = createConvergentSyncStateFromPayload(makeBasePayload([s1, s2, s3]), 'dev-a', 10_000);
  const convergentPayload = withConvergentSyncEnvelope(initialState, {
    syncedAt: 10_000,
    aiSessions: [s1, s2, s3],
  });

  const first = await prepareShardedSyncPayload({
    adapter,
    payload: convergentPayload,
    masterPassword: MASTER_PASSWORD,
    deviceId: 'dev-a',
    deviceName: 'Device A',
    appVersion: '1.2.2',
  });

  assert.equal(first.uploadedShards, 3);
  assert.equal(first.reusedShards, 0);
  assert.equal(first.outgoingPayload.aiSessions, undefined);
  assert.equal(first.outgoingPayload.aiSessionShards?.entries.length, 3);
  assert.equal(backingShards.size, 3);

  // Sharded convergent vault must carry syncSchemaVersion: 3 so pre-sharding v2
  // clients fail closed instead of treating missing inline aiSessions as empty.
  const encryptedSharded = await EncryptionService.encryptPayload(
    first.outgoingPayload,
    MASTER_PASSWORD,
    'dev-a',
    'Device A',
    '1.2.2',
    0,
  );
  assert.equal(encryptedSharded.meta.syncSchemaVersion, 3);

  // Non-sharded convergent vault stays at syncSchemaVersion: 2.
  const encryptedInline = await EncryptionService.encryptPayload(
    convergentPayload,
    MASTER_PASSWORD,
    'dev-a',
    'Device A',
    '1.2.2',
    0,
  );
  assert.equal(encryptedInline.meta.syncSchemaVersion, 2);

  // Edit only s2; s1 and s3 must be reused with zero uploads.
  const s2Edited = makeSession('s2', 'hello two updated', 4000);
  const second = await prepareShardedSyncPayload({
    adapter,
    payload: makeBasePayload([s1, s2Edited, s3], 20_000),
    masterPassword: MASTER_PASSWORD,
    deviceId: 'dev-a',
    deviceName: 'Device A',
    appVersion: '1.2.2',
  });

  assert.equal(second.uploadedShards, 1);
  assert.equal(second.reusedShards, 2);
  assert.equal(stats.putCalls, 4);
});

test('incremental download reuses matching local sessions with zero shard GETs for unchanged chats', async () => {
  const { adapter, stats } = createInMemoryShardAdapter();

  const s1 = makeSession('s1', 'unchanged 1', 1000);
  const s2 = makeSession('s2', 'unchanged 2', 2000);
  const s3 = makeSession('s3', 'new from device A', 3000);

  const prepared = await prepareShardedSyncPayload({
    adapter,
    payload: makeBasePayload([s1, s2, s3]),
    masterPassword: MASTER_PASSWORD,
    deviceId: 'dev-a',
    deviceName: 'Device A',
    appVersion: '1.2.2',
  });

  const hydrated = await hydrateShardedSyncPayload({
    adapter,
    payload: prepared.outgoingPayload,
    masterPassword: MASTER_PASSWORD,
    localSessions: [s1, s2],
  });

  assert.equal(hydrated.localCacheHits, 2);
  assert.equal(hydrated.downloadedShards, 1);
  assert.equal(stats.getCalls, 1);
  assert.equal(hydrated.payload.aiSessionShards, undefined);
  assert.deepEqual(
    hydrated.payload.aiSessions?.map((s) => s.id),
    ['s1', 's2', 's3'],
  );
});

test('two-device restore and external deletion while connected immediately re-upload missing shard', async () => {
  const sharedRemoteShards = new Map<string, SyncedFile>();
  const devA = createInMemoryShardAdapter(sharedRemoteShards);
  const devB = createInMemoryShardAdapter(sharedRemoteShards);
  const devC = createInMemoryShardAdapter(sharedRemoteShards);

  const restoredChat = makeSession('chat-restored', 'important conversation from backup', 1000);
  const otherChat = makeSession('chat-other', 'active conversation', 2000);
  const { contentHash: restoredHash } = await computeSessionContentHash(restoredChat);
  const restoredKey = await computeScopedShardKey(MASTER_PASSWORD, restoredHash);

  // 1. Device A initially syncs both chats.
  await prepareShardedSyncPayload({
    adapter: devA.adapter,
    payload: makeBasePayload([restoredChat, otherChat]),
    masterPassword: MASTER_PASSWORD,
    deviceId: 'dev-a',
    deviceName: 'Device A',
    appVersion: '1.2.2',
  });
  assert.equal(sharedRemoteShards.has(restoredKey), true);

  // 2. Device B syncs with only otherChat -- immutable shards are NOT auto-deleted.
  await prepareShardedSyncPayload({
    adapter: devB.adapter,
    payload: makeBasePayload([otherChat], 3000),
    masterPassword: MASTER_PASSWORD,
    deviceId: 'dev-b',
    deviceName: 'Device B',
    appVersion: '1.2.2',
  });
  assert.equal(sharedRemoteShards.has(restoredKey), true, 'sync must never auto-delete old shards');

  // 3. Even if an external cleanup deletes restoredKey while Device A stays connected,
  //    Device A revalidates shardExists before publishing and immediately re-uploads it!
  sharedRemoteShards.delete(restoredKey);
  assert.equal(sharedRemoteShards.has(restoredKey), false);

  const restoredUpload = await prepareShardedSyncPayload({
    adapter: devA.adapter,
    payload: makeBasePayload([restoredChat, otherChat], 5000),
    masterPassword: MASTER_PASSWORD,
    deviceId: 'dev-a',
    deviceName: 'Device A',
    appVersion: '1.2.2',
  });
  assert.equal(restoredUpload.uploadedShards, 1);
  assert.equal(sharedRemoteShards.has(restoredKey), true);

  // 4. Device C (empty local state) loads the restored conversation cleanly.
  const loadedByC = await hydrateShardedSyncPayload({
    adapter: devC.adapter,
    payload: restoredUpload.outgoingPayload,
    masterPassword: MASTER_PASSWORD,
    localSessions: [],
  });
  assert.deepEqual(
    loadedByC.payload.aiSessions?.map((s) => s.id),
    ['chat-restored', 'chat-other'],
  );
  assert.equal(loadedByC.payload.aiSessions?.[0]?.messages[0]?.content, 'important conversation from backup');
});

test('master password rotation writes new key-scoped shard keys instead of reusing old-password shards', async () => {
  const { adapter, backingShards } = createInMemoryShardAdapter();
  const s1 = makeSession('s1', 'sensitive conversation', 1000);

  const oldUpload = await prepareShardedSyncPayload({
    adapter,
    payload: makeBasePayload([s1]),
    masterPassword: 'old-master-password',
    deviceId: 'dev-a',
    deviceName: 'Device A',
    appVersion: '1.2.2',
  });
  const oldKey = oldUpload.outgoingPayload.aiSessionShards?.entries[0]?.shardKey;
  assert.ok(oldKey);

  // Rotate master password: same plaintext session must get a distinct shardKey
  // and upload a newly encrypted shard that decrypts under the new password.
  const newUpload = await prepareShardedSyncPayload({
    adapter,
    payload: makeBasePayload([s1], 20_000),
    masterPassword: 'new-master-password',
    deviceId: 'dev-a',
    deviceName: 'Device A',
    appVersion: '1.2.2',
  });
  const newKey = newUpload.outgoingPayload.aiSessionShards?.entries[0]?.shardKey;
  assert.ok(newKey);
  assert.notEqual(newKey, oldKey);
  assert.equal(newUpload.uploadedShards, 1);
  assert.equal(backingShards.size, 2);

  // New device with new password decrypts the rotated shard cleanly.
  const hydrated = await hydrateShardedSyncPayload({
    adapter,
    payload: newUpload.outgoingPayload,
    masterPassword: 'new-master-password',
    localSessions: [],
  });
  assert.equal(hydrated.payload.aiSessions?.[0]?.messages[0]?.content, 'sensitive conversation');
});

test('hydrateShardedSyncPayload fails closed on missing or tampered shards and produces legacy-readable inline payload', async () => {
  const { adapter, backingShards } = createInMemoryShardAdapter();
  const s1 = makeSession('s1', 'original message', 1000);
  const { contentHash } = await computeSessionContentHash(s1);
  const shardKey = await computeScopedShardKey(MASTER_PASSWORD, contentHash);

  const prepared = await prepareShardedSyncPayload({
    adapter,
    payload: makeBasePayload([s1]),
    masterPassword: MASTER_PASSWORD,
    deviceId: 'dev-a',
    deviceName: 'Device A',
    appVersion: '1.2.2',
  });

  const hydrated = await hydrateShardedSyncPayload({
    adapter,
    payload: prepared.outgoingPayload,
    masterPassword: MASTER_PASSWORD,
    localSessions: [],
  });
  assert.equal(hydrated.payload.aiSessionShards, undefined);
  assert.equal(hydrated.payload.aiSessions?.length, 1);

  // Tamper with shard content under the same shardKey -> must fail integrity check.
  const tamperedSession = makeSession('s1', 'tampered message', 1000);
  const tamperedShard = await EncryptionService.encryptPayload(
    makeBasePayload([tamperedSession]),
    MASTER_PASSWORD,
    'dev-evil',
    'Evil',
    '1.2.2',
    0,
  );
  backingShards.set(shardKey, tamperedShard);
  await assert.rejects(
    () =>
      hydrateShardedSyncPayload({
        adapter,
        payload: prepared.outgoingPayload,
        masterPassword: MASTER_PASSWORD,
        localSessions: [],
      }),
    /failed integrity verification/i,
  );

  // Delete shard -> must fail closed instead of silently dropping the session.
  backingShards.delete(shardKey);
  await assert.rejects(
    () =>
      hydrateShardedSyncPayload({
        adapter,
        payload: prepared.outgoingPayload,
        masterPassword: MASTER_PASSWORD,
        localSessions: [],
      }),
    /Missing remote AI session shard/i,
  );
});

test('lockImpl clears the stretched shard-key fingerprint cache', async () => {
  clearStretchedKeyFingerprintCache();
  assert.equal(hasCachedStretchedKeyFingerprint(), false);

  await computeScopedShardKey(MASTER_PASSWORD, 'abc123');
  assert.equal(hasCachedStretchedKeyFingerprint(), true);

  const mockManager = {
    state: {
      securityState: 'UNLOCKED',
      unlockedKey: { derivedKey: {} },
    },
    masterPassword: MASTER_PASSWORD,
    bumpSyncSecurityGeneration: () => undefined,
    stopAutoSync: () => undefined,
    emit: () => undefined,
  };
  lockImpl.call(mockManager);

  assert.equal(hasCachedStretchedKeyFingerprint(), false);
  assert.equal(mockManager.masterPassword, null);
  assert.equal(mockManager.state.securityState, 'LOCKED');
});

test('prepareShardedSyncPayload aborts before putShard if security generation changes during shardExists', async () => {
  const backingShards = new Map<string, SyncedFile>();
  let putCalls = 0;
  let generation = 1;
  const adapter: CloudAdapter = {
    provider: 's3',
    isAuthenticated: true,
    initialize: async () => undefined,
    upload: async () => 'etag',
    download: async () => null,
    getMeta: async () => null,
    delete: async () => undefined,
    disconnect: async () => undefined,
    shardExists: async () => {
      // Simulate vault lock / master-key rotation while the probe is in flight.
      generation += 1;
      return false;
    },
    putShard: async (key, file) => {
      putCalls += 1;
      backingShards.set(key, file);
    },
    getShard: async (key) => backingShards.get(key) ?? null,
  };

  const session = makeSession('s-lock', 'sensitive chat', 1000);
  await assert.rejects(
    () =>
      prepareShardedSyncPayload({
        adapter,
        payload: makeBasePayload([session]),
        masterPassword: MASTER_PASSWORD,
        deviceId: 'dev-a',
        deviceName: 'Device A',
        appVersion: '1.2.2',
        assertSecurityGeneration: () => {
          if (generation !== 1) {
            throw new Error('Sync cancelled because master key changed');
          }
        },
      }),
    /master key changed/i,
  );
  assert.equal(putCalls, 0);
  assert.equal(backingShards.size, 0);
});

test('in-flight shard-key derivation does not repopulate cache after lockImpl clears it', async () => {
  clearStretchedKeyFingerprintCache();
  assert.equal(hasCachedStretchedKeyFingerprint(), false);

  const pending = computeScopedShardKey(MASTER_PASSWORD, 'race-hash');
  // Immediately lock before the async sha256Hex + PBKDF2 derivation settles.
  clearStretchedKeyFingerprintCache();
  await pending;

  assert.equal(hasCachedStretchedKeyFingerprint(), false);
});

test('hydrateShardedSyncPayload stops fetching remaining shards when security generation changes', async () => {
  const backingShards = new Map<string, SyncedFile>();
  let getCalls = 0;
  let generation = 1;
  const adapter: CloudAdapter = {
    provider: 's3',
    isAuthenticated: true,
    initialize: async () => undefined,
    upload: async () => 'etag',
    download: async () => null,
    getMeta: async () => null,
    delete: async () => undefined,
    disconnect: async () => undefined,
    shardExists: async (key) => backingShards.has(key),
    putShard: async (key, file) => {
      backingShards.set(key, file);
    },
    getShard: async (key) => {
      getCalls += 1;
      // Lock the vault during the first shard GET; remaining shards must not be fetched.
      generation += 1;
      return backingShards.get(key) ?? null;
    },
  };

  const s1 = makeSession('s1', 'first chat', 1000);
  const s2 = makeSession('s2', 'second chat', 2000);
  const s3 = makeSession('s3', 'third chat', 3000);
  const prepared = await prepareShardedSyncPayload({
    adapter,
    payload: makeBasePayload([s1, s2, s3]),
    masterPassword: MASTER_PASSWORD,
    deviceId: 'dev-a',
    deviceName: 'Device A',
    appVersion: '1.2.2',
  });

  await assert.rejects(
    () =>
      hydrateShardedSyncPayload({
        adapter,
        payload: prepared.outgoingPayload,
        masterPassword: MASTER_PASSWORD,
        localSessions: [],
        assertSecurityGeneration: () => {
          if (generation !== 1) {
            throw new Error('Sync cancelled because master key changed');
          }
        },
      }),
    /master key changed/i,
  );
  assert.equal(getCalls, 1);
});
