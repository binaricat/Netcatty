import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import type { AISession } from '../../infrastructure/ai/types';
import { STORAGE_KEY_AI_SESSIONS_IDB_RECOVERY } from '../../infrastructure/config/storageKeys';
import { MAX_AI_CHAT_ATTACHMENT_BYTES } from '../../domain/aiSessionAttachmentSanitizer';
import { installFakeIndexedDb } from './testSupport/fakeIndexedDb';
import {
  AI_SESSIONS_META_LAST_WRITE_KEY,
  AI_SESSIONS_META_MIGRATION_KEY,
  AI_SESSIONS_META_SCHEMA_VERSION_KEY,
  deleteQuarantinedAiSessionRecords,
  getQuarantinedAiSessionIds,
  idbClearSessions,
  idbDeleteSessionIds,
  idbGetAllSessions,
  idbGetMeta,
  idbPutMeta,
  idbPutSession,
  idbPutSessions,
  isIndexedDbAvailable,
  loadOrMigrateAiSessions,
  measureAiSessionStorageUsage,
  mirrorActiveSessionMapToIdb,
  openAiSessionsIdb,
  readActiveSessionMapFromIdb,
  readAiSessionsIdbRecoveryState,
  resetAiSessionsIdbForTests,
} from './aiSessionIdbStorage';

function makeSession(id: string, updatedAt: number): AISession {
  return {
    id,
    title: id,
    agentId: 'agent',
    scope: { type: 'terminal', targetId: 't' },
    messages: [],
    createdAt: updatedAt,
    updatedAt,
  } as AISession;
}

test('module wrapper roundtrips sessions through the object stores', async () => {
  const idb = installFakeIndexedDb();
  try {
    assert.equal(isIndexedDbAvailable(), true);
    const db = await openAiSessionsIdb();
    assert.equal(db.objectStoreNames.contains('sessions'), true);
    assert.equal(db.objectStoreNames.contains('meta'), true);

    await idbPutSessions(db, [makeSession('chat-a', 2), makeSession('chat-b', 1)]);
    await idbPutSession(db, { ...makeSession('chat-a', 3), title: 'updated' });
    const all = await idbGetAllSessions(db);
    assert.deepEqual(all.map((s) => s.id).sort(), ['chat-a', 'chat-b']);
    assert.equal(all.find((s) => s.id === 'chat-a')?.title, 'updated');

    await idbDeleteSessionIds(db, ['chat-a']);
    assert.deepEqual((await idbGetAllSessions(db)).map((s) => s.id), ['chat-b']);
    await idbClearSessions(db);
    assert.deepEqual(await idbGetAllSessions(db), []);
  } finally {
    idb.restore();
    resetAiSessionsIdbForTests();
  }
});

test('usage reads UTF-8 JSON sizes without changing unreadable or healthy records', async () => {
  const idb = installFakeIndexedDb();
  try {
    const signal = new AbortController().signal;
    assert.deepEqual(await measureAiSessionStorageUsage(signal), { recordCount: 0, jsonBytes: 0, unmeasuredCount: 0 });
    const db = await openAiSessionsIdb();
    const session = { ...makeSession('old-chat', 1), title: '旧聊天 🐈' };
    const bad = { ...makeSession('cycle', 2), data: {} };
    bad.data = bad;
    await idbPutSessions(db, [session, bad]);
    assert.deepEqual(await measureAiSessionStorageUsage(signal), {
      recordCount: 2, jsonBytes: Buffer.byteLength(JSON.stringify(session)), unmeasuredCount: 1,
    });
    assert.deepEqual(idb.db.opCounts.get('sessions'), { put: 2, delete: 0 });
    await assert.rejects(measureAiSessionStorageUsage(AbortSignal.abort()), { name: 'AbortError' });
  } finally {
    idb.restore();
    resetAiSessionsIdbForTests();
  }
});

test('meta store roundtrips schema and active-map records', async () => {
  const idb = installFakeIndexedDb();
  try {
    const db = await openAiSessionsIdb();
    await idbPutMeta(db, AI_SESSIONS_META_SCHEMA_VERSION_KEY, 1);
    await idbPutMeta(db, AI_SESSIONS_META_LAST_WRITE_KEY, 1234);
    assert.equal(await idbGetMeta<number>(db, AI_SESSIONS_META_SCHEMA_VERSION_KEY), 1);
    assert.equal(await idbGetMeta<number>(db, AI_SESSIONS_META_LAST_WRITE_KEY), 1234);
    assert.equal(await idbGetMeta<number>(db, 'missing'), undefined);

    await mirrorActiveSessionMapToIdb({ 'terminal:t': 'chat-a' });
    // Mirror uses its own connection.
    assert.deepEqual(await readActiveSessionMapFromIdb(), { 'terminal:t': 'chat-a' });
  } finally {
    idb.restore();
    resetAiSessionsIdbForTests();
  }
});

test('loadOrMigrateAiSessions reads IndexedDB first and returns its sessions', async () => {
  const idb = installFakeIndexedDb();
  try {
    const db = await openAiSessionsIdb();
    await idbPutSessions(db, [makeSession('idb-chat', 1)]);
    const result = await loadOrMigrateAiSessions(() => JSON.stringify([makeSession('legacy-chat', 2)]));
    assert.equal(result.source, 'indexeddb');
    assert.equal(result.idbFailed, false);
    assert.deepEqual(result.sessions.map((s) => s.id), ['idb-chat']);
    // Legacy key content was not consumed for a migration when IDB has data.
    assert.equal(idb.db.dumpStore('sessions').length, 1);
  } finally {
    idb.restore();
    resetAiSessionsIdbForTests();
  }
});

test('loadOrMigrateAiSessions migrates a populated legacy store into empty IndexedDB, keeping the key untouched', async () => {
  const idb = installFakeIndexedDb();
  try {
    const legacyRaw = JSON.stringify([makeSession('legacy-1', 2), makeSession('legacy-2', 1)]);
    let readCount = 0;
    const result = await loadOrMigrateAiSessions(() => {
      readCount += 1;
      return legacyRaw;
    });
    assert.equal(result.source, 'legacy-localstorage');
    assert.equal(result.idbFailed, false);
    assert.deepEqual(result.sessions.map((s) => s.id).sort(), ['legacy-1', 'legacy-2']);
    // Now in IndexedDB (one record per session).
    assert.deepEqual(
      idb.db.dumpStore('sessions').map((s) => (s as AISession).id).sort(),
      ['legacy-1', 'legacy-2'],
    );
    // Meta records written for the migration.
    const db = await openAiSessionsIdb();
    assert.equal(await idbGetMeta<number>(db, AI_SESSIONS_META_SCHEMA_VERSION_KEY), 1);
    assert.ok(await idbGetMeta<number>(db, AI_SESSIONS_META_LAST_WRITE_KEY));
    assert.ok(readCount >= 1);
    // The legacy raw string itself is only read, never rewritten or removed
    // — the callback is the only interface to the legacy store.
    assert.equal(readCount >= 1, true);
  } finally {
    idb.restore();
    resetAiSessionsIdbForTests();
  }
});

test('loadOrMigrateAiSessions returns none for an empty store without legacy data', async () => {
  const idb = installFakeIndexedDb();
  try {
    const result = await loadOrMigrateAiSessions(() => null);
    assert.equal(result.source, 'none');
    assert.deepEqual(result.sessions, []);
    assert.equal(result.idbFailed, false);
    assert.equal(result.authoritativeEmpty, false, 'a newly created store still permits disk recovery');
    assert.equal(result.migrationPending, false);
  } finally {
    idb.restore();
    resetAiSessionsIdbForTests();
  }
});

test('loadOrMigrateAiSessions treats a legacy empty array as an intentional wipe (no migration, no restore source)', async () => {
  const idb = installFakeIndexedDb();
  try {
    const result = await loadOrMigrateAiSessions(() => '[]');
    assert.equal(result.source, 'none');
    assert.deepEqual(result.sessions, []);
    assert.equal(idb.db.dumpStore('sessions').length, 0);
  } finally {
    idb.restore();
    resetAiSessionsIdbForTests();
  }
});

test('loadOrMigrateAiSessions falls back to legacy localStorage when IndexedDB is corrupt', async () => {
  const idb = installFakeIndexedDb({ failOpen: true });
  try {
    const legacy = [makeSession('legacy-chat', 1)];
    const result = await loadOrMigrateAiSessions(() => JSON.stringify(legacy));
    assert.equal(result.source, 'legacy-localstorage');
    assert.equal(result.idbFailed, true);
    assert.deepEqual(result.sessions, legacy);
  } finally {
    idb.restore();
    resetAiSessionsIdbForTests();
  }
});

test('loadOrMigrateAiSessions falls back to legacy localStorage when IndexedDB is unavailable', async () => {
  const previous = (globalThis as { indexedDB?: unknown }).indexedDB;
  (globalThis as { indexedDB?: unknown }).indexedDB = undefined;
  try {
    const legacy = [makeSession('legacy-chat', 1)];
    const result = await loadOrMigrateAiSessions(() => JSON.stringify(legacy));
    assert.equal(isIndexedDbAvailable(), false);
    assert.equal(result.source, 'legacy-localstorage');
    assert.equal(result.idbFailed, false);
    assert.deepEqual(result.sessions, legacy);
  } finally {
    (globalThis as { indexedDB?: unknown }).indexedDB = previous;
    resetAiSessionsIdbForTests();
  }
});

// ── Issue #4125 review P1②: the migration is one-shot via a persisted marker ──

test('a completed migration is one-shot: a chat deleted afterwards stays deleted on the next boot', async () => {
  const idb = installFakeIndexedDb();
  try {
    const legacyRaw = JSON.stringify([makeSession('legacy-1', 2), makeSession('legacy-2', 1)]);
    const first = await loadOrMigrateAiSessions(() => legacyRaw);
    assert.equal(first.source, 'legacy-localstorage');
    // The marker was persisted after the migration data became durable.
    let db = await openAiSessionsIdb();
    assert.ok(await idbGetMeta(db, AI_SESSIONS_META_MIGRATION_KEY));
    // The user deletes a chat; the legacy key stays behind by design.
    await idbDeleteSessionIds(db, ['legacy-1']);
    // Next boot: the marker is present, so the legacy key is never
    // re-migrated and the deletion is not resurrected.
    const second = await loadOrMigrateAiSessions(() => legacyRaw);
    assert.equal(second.source, 'indexeddb');
    assert.deepEqual(second.sessions.map((s) => s.id), ['legacy-2']);
    assert.equal((await openAiSessionsIdb()).objectStoreNames.contains('sessions'), true);
    db = await openAiSessionsIdb();
    assert.deepEqual((await idbGetAllSessions(db)).map((s) => s.id), ['legacy-2']);
  } finally {
    idb.restore();
    resetAiSessionsIdbForTests();
  }
});

test('an empty IndexedDB store with the migration marker ignores a populated legacy key', async () => {
  const idb = installFakeIndexedDb();
  try {
    // First boot with nothing anywhere records the marker.
    const first = await loadOrMigrateAiSessions(() => null);
    assert.equal(first.source, 'none');
    assert.ok(await idbGetMeta(await openAiSessionsIdb(), AI_SESSIONS_META_MIGRATION_KEY));
    // The user deleted every chat, but the stale legacy key is still there.
    const second = await loadOrMigrateAiSessions(
      () => JSON.stringify([makeSession('resurrected', 1)]),
    );
    assert.equal(second.source, 'none');
    assert.equal(second.authoritativeEmpty, true);
    assert.deepEqual(second.sessions, []);
    assert.equal(idb.db.dumpStore('sessions').length, 0);
  } finally {
    idb.restore();
    resetAiSessionsIdbForTests();
  }
});

test('partial disk migration retries missing IDs beside existing IDB records until all are durable', async () => {
  const idb = installFakeIndexedDb();
  try {
    const primary = makeSession('primary', 3);
    const diskA = makeSession('disk-a', 2);
    const diskB = makeSession('disk-b', 1);
    const diskIds = [diskA.id, diskB.id];
    const db = await openAiSessionsIdb();
    const first = await loadOrMigrateAiSessions(() => JSON.stringify([primary]), diskIds);
    assert.equal(first.migrationPending, true);
    assert.deepEqual(await idbGetAllSessions(db), [primary]);
    assert.equal(await idbGetMeta(db, AI_SESSIONS_META_MIGRATION_KEY), undefined);

    const updated = { ...primary, title: 'edited in IndexedDB', updatedAt: 4 };
    await idbPutSession(db, updated);
    const partial = await loadOrMigrateAiSessions(() => JSON.stringify([primary, diskA]), diskIds);
    assert.equal(partial.migrationPending, true, 'one recovered disk ID does not complete migration');
    assert.deepEqual(partial.sessions, [updated, diskA]);
    assert.equal(await idbGetMeta(db, AI_SESSIONS_META_MIGRATION_KEY), undefined);

    const complete = await loadOrMigrateAiSessions(() => JSON.stringify([primary, diskA, diskB]), diskIds);
    assert.equal(complete.source, 'indexeddb');
    assert.equal(complete.migrationPending, false);
    assert.deepEqual(complete.sessions, [updated, diskA, diskB]);
    assert.deepEqual(await idbGetAllSessions(db), [updated, diskA, diskB]);
    assert.ok(await idbGetMeta(db, AI_SESSIONS_META_MIGRATION_KEY));

    await idbClearSessions(db);
    const deleted = await loadOrMigrateAiSessions(() => {
      assert.fail('completed migration must not retry the stale overflow markers');
    }, diskIds);
    assert.equal(deleted.authoritativeEmpty, true);
    assert.deepEqual(deleted.sessions, []);
  } finally {
    idb.restore();
    resetAiSessionsIdbForTests();
  }
});

test('a pre-marker store that already holds sessions records the marker on boot', async () => {
  const idb = installFakeIndexedDb();
  try {
    const db = await openAiSessionsIdb();
    await idbPutSessions(db, [makeSession('already-here', 1)]);
    const result = await loadOrMigrateAiSessions(() => JSON.stringify([makeSession('legacy', 2)]));
    assert.equal(result.source, 'indexeddb');
    assert.ok(await idbGetMeta(db, AI_SESSIONS_META_MIGRATION_KEY));
    assert.equal(idb.db.dumpStore('sessions').length, 1);
  } finally {
    idb.restore();
    resetAiSessionsIdbForTests();
  }
});

// ── Issue #4765: oversized record crash-breadcrumb quarantine & sanitization ──

function installLocalStorageDom() {
  const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost' });
  const prevStorage = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  Object.defineProperty(globalThis, 'localStorage', { configurable: true, writable: true, value: dom.window.localStorage });
  return {
    dom,
    restore() {
      if (prevStorage) Object.defineProperty(globalThis, 'localStorage', prevStorage);
      else Reflect.deleteProperty(globalThis, 'localStorage');
      dom.window.close();
    },
  };
}

test('crash-breadcrumb recovery promotes an interrupted read on next boot, skips it in reads & measure, and deletes it by key without get()', async () => {
  const env = installLocalStorageDom();
  const readKeys: string[] = [];
  const breadcrumbsObservedDuringGet: Record<string, string | null> = {};
  const idb = installFakeIndexedDb({
    onGet: (storeName, key) => {
      if (storeName !== 'sessions') return;
      readKeys.push(key);
      const raw = env.dom.window.localStorage.getItem(STORAGE_KEY_AI_SESSIONS_IDB_RECOVERY);
      breadcrumbsObservedDuringGet[key] = raw ? JSON.parse(raw).pendingReadId : null;
    },
  });

  try {
    const db = await openAiSessionsIdb();
    await idbPutSessions(db, [
      makeSession('healthy-a', 3),
      makeSession('huge-288mb', 2),
      makeSession('healthy-b', 1),
    ]);

    // First verify normal per-key reads persist pendingReadId synchronously right before store.get(id)
    // and clear it immediately after.
    await idbGetAllSessions(db);
    assert.deepEqual(breadcrumbsObservedDuringGet, {
      'healthy-a': 'healthy-a',
      'huge-288mb': 'huge-288mb',
      'healthy-b': 'healthy-b',
    });
    assert.equal(env.dom.window.localStorage.getItem(STORAGE_KEY_AI_SESSIONS_IDB_RECOVERY), null);

    // Boot #1 crash simulation: renderer exits abruptly while pendingReadId='huge-288mb' is in localStorage.
    readKeys.length = 0;
    env.dom.window.localStorage.setItem(
      STORAGE_KEY_AI_SESSIONS_IDB_RECOVERY,
      JSON.stringify({ pendingReadId: 'huge-288mb', quarantinedIds: [] }),
    );
    resetAiSessionsIdbForTests();

    // Boot #2: pendingReadId is promoted to quarantinedIds, huge-288mb is never read, healthy sessions load cleanly.
    const boot = await loadOrMigrateAiSessions(() => null);
    assert.equal(boot.source, 'indexeddb');
    assert.deepEqual(boot.sessions.map((s) => s.id), ['healthy-a', 'healthy-b']);
    assert.deepEqual(readKeys, ['healthy-a', 'healthy-b']);
    assert.deepEqual(getQuarantinedAiSessionIds(), ['huge-288mb']);
    assert.equal(readAiSessionsIdbRecoveryState().pendingReadId, null);

    // measureAiSessionStorageUsage skips huge-288mb without calling store.get('huge-288mb').
    readKeys.length = 0;
    const usage = await measureAiSessionStorageUsage(new AbortController().signal);
    assert.deepEqual(readKeys, ['healthy-a', 'healthy-b']);
    assert.equal(usage.recordCount, 3);
    assert.equal(usage.unmeasuredCount, 1);
    assert.equal(
      usage.jsonBytes,
      Buffer.byteLength(JSON.stringify(makeSession('healthy-a', 3)))
        + Buffer.byteLength(JSON.stringify(makeSession('healthy-b', 1))),
    );

    // Explicit cleanup deletes huge-288mb by key without ever calling store.get('huge-288mb').
    readKeys.length = 0;
    const deleted = await deleteQuarantinedAiSessionRecords();
    assert.deepEqual(deleted, { deletedIds: ['huge-288mb'], remainingQuarantinedIds: [] });
    assert.deepEqual(readKeys, []);
    assert.deepEqual(
      idb.db.dumpStore('sessions').map((s) => (s as AISession).id),
      ['healthy-a', 'healthy-b'],
    );
    assert.equal(env.dom.window.localStorage.getItem(STORAGE_KEY_AI_SESSIONS_IDB_RECOVERY), null);
  } finally {
    idb.restore();
    resetAiSessionsIdbForTests();
    env.restore();
  }
});

test('a JS error during single-key store.get(id) quarantines that record and still loads all healthy sessions', async () => {
  const env = installLocalStorageDom();
  const readKeys: string[] = [];
  const idb = installFakeIndexedDb({
    onGet: (storeName, key) => {
      if (storeName === 'sessions') readKeys.push(key);
    },
    failGetForIds: {
      'corrupt-record': new RangeError('DataCloneError: value too large'),
    },
  });

  try {
    const db = await openAiSessionsIdb();
    await idbPutSessions(db, [
      makeSession('good-1', 3),
      makeSession('corrupt-record', 2),
      makeSession('good-2', 1),
    ]);

    const first = await idbGetAllSessions(db);
    assert.deepEqual(first.map((s) => s.id), ['good-1', 'good-2']);
    assert.deepEqual(getQuarantinedAiSessionIds(), ['corrupt-record']);
    assert.equal(readAiSessionsIdbRecoveryState().pendingReadId, null);

    // Subsequent reads skip the quarantined key entirely.
    readKeys.length = 0;
    const second = await idbGetAllSessions(db);
    assert.deepEqual(second.map((s) => s.id), ['good-1', 'good-2']);
    assert.deepEqual(readKeys, ['good-1', 'good-2']);
  } finally {
    idb.restore();
    resetAiSessionsIdbForTests();
    env.restore();
  }
});

test('legacy cleanup never resurrects a chat deleted while reading the next key', async () => {
  const env = installLocalStorageDom();
  const idb = installFakeIndexedDb({
    onGet(store, key) {
      if (store === 'sessions' && key === 'second') {
        idb.db.getOrCreateStore(store).delete('first');
      }
    },
  });
  try {
    const db = await openAiSessionsIdb();
    const first = makeSession('first', 1);
    first.messages = [{
      id: 'msg', role: 'user', content: 'legacy', timestamp: 1,
      attachments: [{ mediaType: 'application/zip', filename: 'large.zip',
        base64Data: 'A'.repeat(Math.ceil((MAX_AI_CHAT_ATTACHMENT_BYTES + 12) / 3) * 4) }],
    }];
    await idbPutSessions(db, [first, makeSession('second', 2)]);
    const loaded = await idbGetAllSessions(db);
    assert.deepEqual(loaded.map(session => session.id), ['second']);
    assert.deepEqual((idb.db.dumpStore('sessions') as AISession[]).map(s => s.id), ['second']);
  } finally {
    idb.restore();
    resetAiSessionsIdbForTests();
    env.restore();
  }
});

test('readable legacy sessions with >20 MiB attachments are sanitized and written back cleanly on read', async () => {
  const env = installLocalStorageDom();
  const idb = installFakeIndexedDb();

  try {
    const db = await openAiSessionsIdb();
    const smallBase64 = Buffer.from('small-content').toString('base64');
    // Slightly over 20 MiB decoded (~28M base64 chars)
    const oversizedBase64 = 'A'.repeat(Math.ceil((MAX_AI_CHAT_ATTACHMENT_BYTES + 12) / 3) * 4);
    const legacySession: AISession = {
      ...makeSession('legacy-big-att', 5),
      messages: [
        {
          id: 'msg-1',
          role: 'user',
          content: 'Keep this message text',
          timestamp: 5,
          attachments: [
            {
              base64Data: smallBase64,
              mediaType: 'text/plain',
              filename: 'notes.txt',
            },
            {
              base64Data: oversizedBase64,
              mediaType: 'application/zip',
              filename: 'archive.zip',
            },
          ],
        },
      ],
    };
    await idbPutSessions(db, [legacySession]);

    const loaded = await idbGetAllSessions(db);
    assert.equal(loaded.length, 1);
    const [msg] = loaded[0].messages;
    assert.equal(msg.content, 'Keep this message text');
    assert.equal(msg.attachments?.[0].base64Data, smallBase64);
    assert.equal(msg.attachments?.[0].contentUnavailable, undefined);
    assert.equal(msg.attachments?.[1].base64Data, '');
    assert.equal(msg.attachments?.[1].contentUnavailable, true);
    assert.equal(msg.attachments?.[1].filename, 'archive.zip');

    // Verify the sanitized session was written back to IndexedDB.
    const stored = idb.db.dumpStore('sessions')[0] as AISession;
    assert.equal(stored.messages[0].attachments?.[1].base64Data, '');
    assert.equal(stored.messages[0].attachments?.[1].contentUnavailable, true);
  } finally {
    idb.restore();
    resetAiSessionsIdbForTests();
    env.restore();
  }
});

test('aborting measureAiSessionStorageUsage mid-scan never leaves a stale pendingReadId breadcrumb', async () => {
  const env = installLocalStorageDom();
  const controller = new AbortController();
  const idb = installFakeIndexedDb({
    onGet: (storeName, key) => {
      if (storeName === 'sessions' && key === 'chat-1') {
        controller.abort();
      }
    },
  });

  try {
    const db = await openAiSessionsIdb();
    await idbPutSessions(db, [makeSession('chat-1', 2), makeSession('chat-2', 1)]);
    await assert.rejects(measureAiSessionStorageUsage(controller.signal), { name: 'AbortError' });
    assert.deepEqual(readAiSessionsIdbRecoveryState(), { pendingReadId: null, quarantinedIds: [] });
  } finally {
    idb.restore();
    resetAiSessionsIdbForTests();
    env.restore();
  }
});
