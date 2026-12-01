import assert from 'node:assert/strict';
import test from 'node:test';

import type { AISession } from '../../ai/types.ts';
import type { SyncPayload } from '../../../domain/sync.ts';
import {
  isSafeShardObjectKey,
  validateShardManifest,
  type AiSessionShardManifestV1,
} from '../../../domain/syncShards.ts';
import type { CloudAdapter } from '../adapters/index.ts';
import {
  cleanupStaleShardsBestEffort,
  encryptSessionShard,
  hydrateShardedAiSessionsFromRemote,
  importShardDek,
  prepareShardedOutgoingPayload,
} from './shardedAiSessionSync.ts';

const NOW = 1_700_000_000_000;

function makeSession(id: string, text: string, updatedAt = NOW): AISession {
  return {
    id,
    title: `Chat ${id}`,
    createdAt: NOW - 1000,
    updatedAt,
    messages: [
      {
        id: `${id}-m1`,
        role: 'user',
        content: text,
        timestamp: updatedAt,
      },
    ],
  } as unknown as AISession;
}

function makePayload(aiSessions?: AISession[], aiSessionShards?: AiSessionShardManifestV1): SyncPayload {
  return {
    hosts: [],
    keys: [],
    snippets: [],
    customGroups: [],
    syncedAt: NOW,
    ...(aiSessions !== undefined ? { aiSessions } : {}),
    ...(aiSessionShards !== undefined ? { aiSessionShards } : {}),
  };
}

function createInMemoryShardedAdapter(options: {
  supportsShardedObjects?: boolean;
  failWriteOnKeyIndex?: number;
} = {}) {
  const objects = new Map<string, Uint8Array>();
  const reads: string[] = [];
  const writes: string[] = [];
  const deletes: string[] = [];
  let writeAttempt = 0;

  const adapter: CloudAdapter = {
    isAuthenticated: true,
    accountInfo: { id: 'test', name: 'Test S3' },
    resourceId: 'netcatty-vault.json',
    supportsShardedObjects: options.supportsShardedObjects ?? true,
    signOut() {},
    async initializeSync() { return 'netcatty-vault.json'; },
    async upload() { return 'netcatty-vault.json'; },
    async download() { return null; },
    async deleteSync() {},
    getTokens() { return null; },
    async readShardObject(objectKey: string) {
      reads.push(objectKey);
      return objects.get(objectKey) ?? null;
    },
    async writeShardObject(objectKey: string, bytes: Uint8Array) {
      writeAttempt += 1;
      if (options.failWriteOnKeyIndex != null && writeAttempt === options.failWriteOnKeyIndex) {
        throw new Error('simulated network drop mid-shard upload');
      }
      writes.push(objectKey);
      objects.set(objectKey, new Uint8Array(bytes));
    },
    async deleteShardObject(objectKey: string) {
      deletes.push(objectKey);
      objects.delete(objectKey);
    },
  };

  return { adapter, objects, reads, writes, deletes };
}

test('incremental sharded sync uploads only changed sessions, reuses unchanged local sessions on download, and cleans stale shards after commit', async () => {
  const { adapter, objects, reads, writes, deletes } = createInMemoryShardedAdapter();
  const s1 = makeSession('s1', 'hello world', NOW);
  const s2 = makeSession('s2', 'second chat', NOW);
  const s3 = makeSession('s3', 'third chat', NOW);

  // Initial sharded upload: all 3 sessions uploaded as separate immutable shards.
  const first = await prepareShardedOutgoingPayload(
    adapter,
    makePayload([s1, s2, s3]),
    null,
    'sharded',
  );
  assert.equal(first.uploadedShardCount, 3);
  assert.equal(first.reusedShardCount, 0);
  assert.equal(first.payloadForVault.aiSessions, undefined);
  assert.ok(first.payloadForVault.aiSessionShards);
  assert.equal(writes.length, 3);
  assert.equal(first.staleKeysToGc.length, 0);

  // Modify only s2 -> only 1 new shard should be uploaded, s1 and s3 reused!
  const s2Updated = makeSession('s2', 'second chat with new message', NOW + 5000);
  writes.length = 0;
  const second = await prepareShardedOutgoingPayload(
    adapter,
    makePayload([s1, s2Updated, s3]),
    first.payloadForVault.aiSessionShards,
    'sharded',
  );
  assert.equal(second.uploadedShardCount, 1);
  assert.equal(second.reusedShardCount, 2);
  assert.equal(writes.length, 1);
  assert.equal(second.staleKeysToGc.length, 1);
  // Old shard is still present BEFORE post-commit GC (concurrent readers stay safe).
  assert.equal(objects.has(second.staleKeysToGc[0]), true);

  // Hydrate on another device that already has s1 & s3 locally -> only s2 should be downloaded!
  reads.length = 0;
  const hydrated = await hydrateShardedAiSessionsFromRemote(
    adapter,
    second.payloadForVault,
    [s1, s3],
  );
  assert.equal(reads.length, 1);
  assert.equal(hydrated.aiSessions?.length, 3);
  const byId = new Map(hydrated.aiSessions!.map((s) => [s.id, s]));
  assert.deepEqual(byId.get('s2'), s2Updated);

  // Phase 3: post-verification GC removes only the superseded s2 shard.
  await cleanupStaleShardsBestEffort(adapter, second.staleKeysToGc);
  assert.equal(deletes.length, 1);
  assert.equal(objects.has(second.staleKeysToGc[0]), false);
  assert.equal(objects.size, 3);
});

test('backward compatibility: legacy inline payloads pass through and unsupported adapters fall back to single-file mode', async () => {
  const legacyAdapter = createInMemoryShardedAdapter({ supportsShardedObjects: false });
  const s1 = makeSession('s1', 'legacy content');
  const legacyPayload = makePayload([s1]);

  // Hydrating a legacy payload without aiSessionShards is a no-op.
  const hydrated = await hydrateShardedAiSessionsFromRemote(legacyAdapter.adapter, legacyPayload);
  assert.deepEqual(hydrated.aiSessions, [s1]);

  // Even if sharded mode is requested, an unsupported adapter falls back cleanly to inline single-file.
  const prepared = await prepareShardedOutgoingPayload(
    legacyAdapter.adapter,
    legacyPayload,
    null,
    'sharded',
  );
  assert.equal(prepared.uploadedShardCount, 0);
  assert.equal(prepared.payloadForVault.aiSessionShards, undefined);
  assert.deepEqual(prepared.payloadForVault.aiSessions, [s1]);
});

test('two-phase commit safety: shard upload failure aborts before core vault manifest is produced', async () => {
  const { adapter } = createInMemoryShardedAdapter({ failWriteOnKeyIndex: 2 });
  const s1 = makeSession('s1', 'one');
  const s2 = makeSession('s2', 'two');

  await assert.rejects(
    () => prepareShardedOutgoingPayload(adapter, makePayload([s1, s2]), null, 'sharded'),
    /simulated network drop mid-shard upload/,
  );
});

test('fail-closed safety: missing shard (404) aborts hydration instead of dropping the session', async () => {
  const { adapter, objects } = createInMemoryShardedAdapter();
  const s1 = makeSession('s1', 'important session 1');
  const s2 = makeSession('s2', 'important session 2');

  const prepared = await prepareShardedOutgoingPayload(adapter, makePayload([s1, s2]), null, 'sharded');
  const manifest = prepared.payloadForVault.aiSessionShards!;

  // Delete s2 shard from remote to simulate partial loss / 404.
  objects.delete(manifest.entries.s2.objectKey);

  await assert.rejects(
    () => hydrateShardedAiSessionsFromRemote(adapter, prepared.payloadForVault, []),
    /Missing AI session shard.*aborting sync to prevent data loss/,
  );
});

test('integrity safety: truncated ciphertext, flipped byte, or SHA-256 hash mismatch are all rejected', async () => {
  const { adapter, objects } = createInMemoryShardedAdapter();
  const s1 = makeSession('s1', 'sensitive transcript');

  const prepared = await prepareShardedOutgoingPayload(adapter, makePayload([s1]), null, 'sharded');
  const manifest = prepared.payloadForVault.aiSessionShards!;
  const key = manifest.entries.s1.objectKey;
  const originalBytes = new Uint8Array(objects.get(key)!);

  // 1. Truncated shard -> AES-GCM rejects.
  objects.set(key, originalBytes.slice(0, Math.floor(originalBytes.byteLength / 2)));
  await assert.rejects(() => hydrateShardedAiSessionsFromRemote(adapter, prepared.payloadForVault, []));

  // 2. Single-bit corruption -> AES-GCM authentication tag rejects.
  const flipped = new Uint8Array(originalBytes);
  flipped[flipped.byteLength - 1] ^= 0x01;
  objects.set(key, flipped);
  await assert.rejects(() => hydrateShardedAiSessionsFromRemote(adapter, prepared.payloadForVault, []));

  // 3. Valid AES-GCM ciphertext with tampered session body -> SHA-256 contentHash check rejects.
  const dekKey = await importShardDek(manifest.dek);
  const tampered = makeSession('s1', 'tampered transcript');
  objects.set(key, await encryptSessionShard(tampered, dekKey));
  await assert.rejects(
    () => hydrateShardedAiSessionsFromRemote(adapter, prepared.payloadForVault, []),
    /Shard integrity check failed/,
  );
});

test('security: shard manifest rejects path traversal or malformed object keys', () => {
  assert.equal(isSafeShardObjectKey('../netcatty-vault.json'), false);
  assert.equal(isSafeShardObjectKey('shards/netcatty-shard-0123456789abcdef-0123456789abcdef.enc'), false);
  assert.equal(isSafeShardObjectKey('netcatty-shard-0123456789abcdef-0123456789abcdef.enc'), true);

  const badManifest = {
    version: 1,
    mode: 'sharded',
    dek: 'A'.repeat(44),
    entries: {
      s1: {
        id: 's1',
        objectKey: '../escape.enc',
        contentHash: 'a'.repeat(64),
        updatedAt: NOW,
      },
    },
  };
  assert.equal(validateShardManifest(badManifest), null);
});
