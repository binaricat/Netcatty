import assert from 'node:assert/strict';
import test from 'node:test';

import type { AISession } from '../../infrastructure/ai/types.ts';
import { installFakeIndexedDb } from './testSupport/fakeIndexedDb.ts';
import {
  idbGetAllSessions,
  idbGetSessionStorageStats,
  idbPutSessions,
  openAiSessionsIdb,
  resetAiSessionsIdbForTests,
} from './aiSessionIdbStorage.ts';

test('large AI sessions are transparently gzip-compressed in IndexedDB and round-trip identically', async () => {
  const fake = installFakeIndexedDb();
  resetAiSessionsIdbForTests();
  try {
    const db = await openAiSessionsIdb();
    const smallSession: AISession = {
      id: 'small-1',
      title: 'Small chat',
      agentId: 'catty',
      scope: { type: 'global' },
      messages: [{ id: 'm1', role: 'user', content: 'hi', timestamp: 1 }],
      createdAt: 1,
      updatedAt: 1,
    };
    const largeSession: AISession = {
      id: 'large-1',
      title: 'Large chat',
      agentId: 'catty',
      scope: { type: 'global' },
      messages: Array.from({ length: 40 }, (_, i) => ({
        id: `m-${i}`,
        role: i % 2 === 0 ? 'user' : 'assistant',
        content: `Repeated diagnostic log output line ${i}: `.repeat(40),
        timestamp: 100 + i,
      })),
      createdAt: 100,
      updatedAt: 200,
    };

    await idbPutSessions(db, [smallSession, largeSession]);

    const rawRecords = fake.db.dumpStore('sessions') as Array<Record<string, unknown>>;
    const rawLarge = rawRecords.find((r) => r.id === 'large-1');
    const rawSmall = rawRecords.find((r) => r.id === 'small-1');
    assert.equal(rawLarge?.__compressed, 'gzip-v1');
    assert.ok(rawLarge?.payload instanceof Uint8Array);
    assert.equal(rawSmall?.__compressed, undefined);

    const stats = await idbGetSessionStorageStats(db);
    assert.equal(stats.sessionCount, 2);
    assert.equal(stats.compressedCount, 1);
    assert.ok(stats.totalStoredBytes < stats.totalRawBytes * 0.25);

    const restored = await idbGetAllSessions(db);
    assert.deepEqual(
      restored.find((s) => s.id === 'large-1'),
      largeSession,
    );
    assert.deepEqual(
      restored.find((s) => s.id === 'small-1'),
      smallSession,
    );
  } finally {
    resetAiSessionsIdbForTests();
    fake.restore();
  }
});
