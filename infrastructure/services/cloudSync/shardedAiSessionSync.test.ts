import assert from 'node:assert/strict';
import test from 'node:test';

import type { SyncPayload, SyncedFile } from '../../../domain/sync';
import type { AISession } from '../../ai/types';
import { EncryptionService } from '../EncryptionService';
import type { CloudAdapter } from '../adapters';
import {
  computeSessionContentHash,
  hydrateShardedSyncPayload,
  prepareShardedSyncPayload,
} from './shardedAiSessionSync';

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

test('incremental upload writes only changed session shards and keeps core vault slim', async () => {
  const { adapter, backingShards, stats } = createInMemoryShardAdapter();
  const confirmed = new Set<string>();

  const s1 = makeSession('s1', 'hello one', 1000);
  const s2 = makeSession('s2', 'hello two', 2000);
  const s3 = makeSession('s3', 'hello three', 3000);

  const first = await prepareShardedSyncPayload({
    adapter,
    payload: makeBasePayload([s1, s2, s3]),
    masterPassword: MASTER_PASSWORD,
    deviceId: 'dev-a',
    deviceName: 'Device A',
    appVersion: '1.2.2',
    confirmedHashes: confirmed,
  });

  assert.equal(first.uploadedShards, 3);
  assert.equal(first.reusedShards, 0);
  assert.equal(first.outgoingPayload.aiSessions, undefined);
  assert.equal(first.outgoingPayload.aiSessionShards?.entries.length, 3);
  assert.equal(backingShards.size, 3);

  // Edit only s2; s1 and s3 must be reused with zero uploads.
  const s2Edited = makeSession('s2', 'hello two updated', 4000);
  const second = await prepareShardedSyncPayload({
    adapter,
    payload: makeBasePayload([s1, s2Edited, s3], 20_000),
    masterPassword: MASTER_PASSWORD,
    deviceId: 'dev-a',
    deviceName: 'Device A',
    appVersion: '1.2.2',
    confirmedHashes: confirmed,
  });

  assert.equal(second.uploadedShards, 1);
  assert.equal(second.reusedShards, 2);
  assert.equal(stats.putCalls, 4);
});

test('incremental download reuses matching local sessions with zero shard GETs for unchanged chats', async () => {
  const { adapter, stats } = createInMemoryShardAdapter();
  const confirmed = new Set<string>();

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
    confirmedHashes: confirmed,
  });

  // Device B already has s1 and s2 locally; only s3 should be downloaded.
  const hydrated = await hydrateShardedSyncPayload({
    adapter,
    payload: prepared.outgoingPayload,
    masterPassword: MASTER_PASSWORD,
    localSessions: [s1, s2],
    confirmedHashes: new Set<string>(),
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

test('two-device restore self-heals even if a remote shard was externally deleted (#4605 scenario)', async () => {
  const sharedRemoteShards = new Map<string, SyncedFile>();
  const devA = createInMemoryShardAdapter(sharedRemoteShards);
  const devB = createInMemoryShardAdapter(sharedRemoteShards);
  const devC = createInMemoryShardAdapter(sharedRemoteShards);

  const restoredChat = makeSession('chat-restored', 'important conversation from backup', 1000);
  const otherChat = makeSession('chat-other', 'active conversation', 2000);
  const { contentHash: restoredHash } = await computeSessionContentHash(restoredChat);

  // 1. Device A initially syncs both chats.
  const confirmedA = new Set<string>();
  await prepareShardedSyncPayload({
    adapter: devA.adapter,
    payload: makeBasePayload([restoredChat, otherChat]),
    masterPassword: MASTER_PASSWORD,
    deviceId: 'dev-a',
    deviceName: 'Device A',
    appVersion: '1.2.2',
    confirmedHashes: confirmedA,
  });
  assert.equal(sharedRemoteShards.has(restoredHash), true);

  // 2. Device B syncs with only otherChat — immutable shards are NOT auto-deleted.
  await prepareShardedSyncPayload({
    adapter: devB.adapter,
    payload: makeBasePayload([otherChat], 3000),
    masterPassword: MASTER_PASSWORD,
    deviceId: 'dev-b',
    deviceName: 'Device B',
    appVersion: '1.2.2',
    confirmedHashes: new Set<string>(),
  });
  assert.equal(sharedRemoteShards.has(restoredHash), true, 'sync must never auto-delete old shards');

  // 3. Even if an external cleanup deletes restoredHash, Device A restoring from
  //    local backup (fresh cache) probes shardExists and re-materializes it!
  sharedRemoteShards.delete(restoredHash);
  assert.equal(sharedRemoteShards.has(restoredHash), false);

  const restoredUpload = await prepareShardedSyncPayload({
    adapter: devA.adapter,
    payload: makeBasePayload([restoredChat, otherChat], 5000),
    masterPassword: MASTER_PASSWORD,
    deviceId: 'dev-a',
    deviceName: 'Device A',
    appVersion: '1.2.2',
    confirmedHashes: new Set<string>(), // fresh session / post-restore
  });
  assert.equal(restoredUpload.uploadedShards, 1);
  assert.equal(sharedRemoteShards.has(restoredHash), true);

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

test('hydrateShardedSyncPayload fails closed on missing or tampered shards and produces legacy-readable inline payload', async () => {
  const { adapter, backingShards } = createInMemoryShardAdapter();
  const s1 = makeSession('s1', 'original message', 1000);
  const { contentHash } = await computeSessionContentHash(s1);

  const prepared = await prepareShardedSyncPayload({
    adapter,
    payload: makeBasePayload([s1]),
    masterPassword: MASTER_PASSWORD,
    deviceId: 'dev-a',
    deviceName: 'Device A',
    appVersion: '1.2.2',
    confirmedHashes: new Set<string>(),
  });

  // Hydrated payload has inline aiSessions and no aiSessionShards (legacy-compatible).
  const hydrated = await hydrateShardedSyncPayload({
    adapter,
    payload: prepared.outgoingPayload,
    masterPassword: MASTER_PASSWORD,
    localSessions: [],
  });
  assert.equal(hydrated.payload.aiSessionShards, undefined);
  assert.equal(hydrated.payload.aiSessions?.length, 1);

  // Tamper with shard content under the same hash key → must fail integrity check.
  const tamperedSession = makeSession('s1', 'tampered message', 1000);
  const tamperedShard = await EncryptionService.encryptPayload(
    makeBasePayload([tamperedSession]),
    MASTER_PASSWORD,
    'dev-evil',
    'Evil',
    '1.2.2',
    0,
  );
  backingShards.set(contentHash, tamperedShard);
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

  // Delete shard → must fail closed instead of silently dropping the session.
  backingShards.delete(contentHash);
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
