import { installBrowserLockFixture } from "./testSupport/browserLockFixture";
import test from 'node:test';
import assert from 'node:assert/strict';
import type { AISession } from '../infrastructure/ai/types';
import type { SyncPayload } from '../domain/sync';
import { withSyncReliabilityMeta } from '../domain/syncReliability';
import { stripAiSessionPayloadForSync } from '../domain/syncMerge';
import React from 'react';
import { act, create, type ReactTestRenderer } from 'react-test-renderer';
import { getAgentRuntime } from '../infrastructure/ai/harness/globalAgentRuntime';
import { useAIChatStreaming, type UseAIChatStreamingReturn } from './state/useAIChatStreaming';
import { installFakeIndexedDb } from './state/testSupport/fakeIndexedDb';
import { idbPutSessions, openAiSessionsIdb } from './state/aiSessionIdbStorage';

installBrowserLockFixture();

const storage = new Map<string, string>();
const events = new EventTarget();
Object.defineProperty(globalThis, 'localStorage', { configurable: true, value: {
  getItem: (key: string) => storage.get(key) ?? null,
  setItem: (key: string, value: string) => storage.set(key, value),
  removeItem: (key: string) => storage.delete(key),
} });
Object.defineProperty(globalThis, 'window', { configurable: true, value: events });
const keys = await import('../infrastructure/config/storageKeys');
const snapshots = await import('./state/aiStateSnapshots');
const { getAISessionsSnapshot } = await import('./state/aiSessionsStore');
const {
  buildCloudSyncPayload, buildLocalVaultPayload, collectAiSessionsForSync,
  applySyncPayload, applyLocalVaultPayload, hasMeaningfulSyncData,
  setAiSessionsSyncPreference,
  hasCloudSyncEntityData, hasMeaningfulCloudSyncData, shouldPromptCloudVaultRecovery,
} = await import('./syncPayload');

const vault = { hosts: [], keys: [], identities: [], snippets: [], customGroups: [], knownHosts: [] };
const remotePayload = (aiSessions: AISession[]): SyncPayload => ({ ...vault, aiSessions, syncedAt: 1 });
const session = (): AISession => ({
  id: 'chat', title: 'Chat', agentId: 'catty', scope: { type: 'global' }, createdAt: 1, updatedAt: 2,
  messages: [{ id: 'message', role: 'user', content: 'Inspect', timestamp: 1, attachments: [{
    filename: 'terminal.log', mediaType: 'text/plain', terminalSelection: true,
    base64Data: 'cHJpdmF0ZQ==', previewText: 'private', filePath: '/private/device/file', lineCount: 1,
  }] }],
});
function save(sessions: AISession[], enabled = true) {
  snapshots.setLatestAISessionsSnapshot(sessions);
  storage.set(keys.STORAGE_KEY_AI_SESSIONS, JSON.stringify(sessions));
  storage.set(keys.STORAGE_KEY_CLOUD_SYNC_AI_SESSIONS, JSON.stringify({ enabled }));
}
test.beforeEach(() => {
  storage.clear();
  save([], false);
  snapshots.__resetIdbPersistenceForTests();
});
test.afterEach(() => {
  snapshots.__resetIdbPersistenceForTests();
});

// Issue #4125 review P1①: a sync round that runs before the boot hydration
// has settled must not collect (and persist) the stale legacy store — it
// would overwrite newer IndexedDB records with pre-migration data.
test('a sync round before boot hydration skips chat collection and never overwrites IndexedDB with stale legacy data', async () => {
  const idb = installFakeIndexedDb();
  try {
    snapshots.__resetIdbPersistenceForTests();
    snapshots.__resetAiSessionsHydrationForTests(); // boot load still pending
    const newer = { ...session(), title: 'Newer IndexedDB copy', updatedAt: 9 };
    await idbPutSessions(await openAiSessionsIdb(), [newer]);
    // Stale pre-migration copy left in the read-only legacy key.
    storage.set(keys.STORAGE_KEY_AI_SESSIONS, JSON.stringify([{ ...session(), title: 'Stale legacy copy', updatedAt: 1 }]));
    storage.set(keys.STORAGE_KEY_CLOUD_SYNC_AI_SESSIONS, JSON.stringify({ enabled: true }));
    snapshots.setLatestAISessionsSnapshot(null as unknown as AISession[]);
    // Pre-hydration collection skips the round entirely.
    assert.equal(collectAiSessionsForSync(), undefined);
    await snapshots.__flushIdbWritesForTests();
    assert.equal(
      idb.db.dumpStore('sessions').find((s) => (s as AISession).id === 'chat')?.title,
      'Newer IndexedDB copy',
    );
    // After hydration the collector returns the live snapshot again.
    snapshots.markAiSessionsHydrationComplete();
    const hydrated = [newer];
    snapshots.seedLastPersistedSessions(hydrated);
    snapshots.setLatestAISessionsSnapshot(hydrated);
    assert.equal(collectAiSessionsForSync()?.[0].title, 'Newer IndexedDB copy');
  } finally {
    idb.restore();
    snapshots.__resetIdbPersistenceForTests();
  }
});

test('actual manual upload and auto collector honor consent and explicit empty', async () => {
  save([session()], false);
  const options = { collectPluginSidecars: () => undefined };
  assert.equal((await buildCloudSyncPayload(vault, [], options)).aiSessions, undefined);
  assert.equal(collectAiSessionsForSync(), undefined);
  save([], true);
  assert.deepEqual((await buildCloudSyncPayload(vault, [], options)).aiSessions, []);
  assert.deepEqual(collectAiSessionsForSync(), []);
  save([session()], true);
  const cloud = await buildCloudSyncPayload(vault, [], options);
  assert.equal(cloud.aiSessions?.length, 1);
  assert.deepEqual(cloud.aiSessions, collectAiSessionsForSync());
  assert.equal(JSON.stringify(cloud).includes('cHJpdmF0ZQ=='), false);
  assert.equal(JSON.stringify(cloud).includes('/private/device/file'), false);
  assert.equal(JSON.stringify(cloud.aiSessions?.[0].messages[0].attachments).includes('private'), false);
});

test('sync persistence survives restart beyond the local-only history limits', () => {
  const many = Array.from({ length: 51 }, (_, index) => ({ ...session(), id: `chat-${index}`, updatedAt: index,
    messages: Array.from({ length: 201 }, (_, turn) => ({ id: `m-${turn}`, role: 'user' as const, content: 'History', timestamp: turn })) }));
  save(many);
  assert.equal(snapshots.writeSessionsForStorage(many), true);
  assert.equal(collectAiSessionsForSync()?.length, 51);
  snapshots.setLatestAISessionsSnapshot(null as unknown as AISession[]);
  const afterRestart = collectAiSessionsForSync()!;
  assert.equal(afterRestart.length, 51);
  assert.equal(afterRestart[0].messages.length, 201);
  save(many, false);
  assert.equal(snapshots.writeSessionsForStorage(many), true);
  // Issue #4123: the persisted set now lives in IndexedDB (per-record
  // writes); the legacy localStorage key is a read-only fallback. The
  // session-count cap rose to 1000, so all 51 chats survive retention —
  // only the per-session message cap (200) still trims.
  const localOnly = snapshots.getPersistedAiSessionsSnapshot();
  assert.equal(localOnly.length, 51);
  assert.equal(localOnly[0].messages.length, 200);
});

test('legacy localStorage quota failures no longer block sync upload', async () => {
  save([session()]);
  const original = globalThis.localStorage.setItem;
  globalThis.localStorage.setItem = (key, value) => {
    if (key === keys.STORAGE_KEY_AI_SESSIONS) throw new DOMException('Full', 'QuotaExceededError');
    original(key, value);
  };
  snapshots.setLatestAISessionsSnapshot([{ ...session(), title: 'Unsaved change' }]);
  try {
    // Persistence moved to IndexedDB (issue #4123), so the legacy key's
    // quota can no longer fail the collect step; the in-memory snapshot is
    // the source of truth for the upload.
    const cloud = await buildCloudSyncPayload(vault, [], { collectPluginSidecars: () => undefined });
    assert.equal(cloud.aiSessions?.[0].title, 'Unsaved change');
    assert.equal(JSON.stringify(cloud).includes('cHJpdmF0ZQ=='), false);
    const backup = buildLocalVaultPayload(vault);
    assert.equal(backup.aiSessions?.[0].title, 'Unsaved change');
    assert.equal(backup.aiSessions?.[0].messages[0].attachments?.[0].base64Data, 'cHJpdmF0ZQ==');
  } finally { globalThis.localStorage.setItem = original; }
});

test('failed opt-in preference commit leaves local chats and native threads untouched', async () => {
  const local = { ...session(), externalSessionId: 'native-thread' };
  save([local], false);
  const original = globalThis.localStorage.setItem;
  const cleanups: string[] = [];
  Object.assign(window, { netcatty: { aiSdkAgentCleanup: async (id: string) => { cleanups.push(id); return { ok: true }; } } });
  globalThis.localStorage.setItem = (key, value) => {
    if (key === keys.STORAGE_KEY_CLOUD_SYNC_AI_SESSIONS) throw new DOMException('Full', 'QuotaExceededError');
    original(key, value);
  };
  const incoming = { ...session(), updatedAt: 3, messages: [...session().messages,
    { id: 'remote', role: 'assistant' as const, content: 'Remote turn', timestamp: 3 }] };
  try {
    await assert.rejects(setAiSessionsSyncPreference(true, async () => [remotePayload([incoming])]), /preference|enable/i);
    assert.deepEqual(snapshots.latestAISessionsSnapshot, [local]);
    assert.deepEqual(JSON.parse(storage.get(keys.STORAGE_KEY_AI_SESSIONS)!), [local]);
    assert.deepEqual(cleanups, []);
    assert.equal(JSON.parse(storage.get(keys.STORAGE_KEY_CLOUD_SYNC_AI_SESSIONS)!).enabled, false);
  } finally { globalThis.localStorage.setItem = original; delete (window as unknown as { netcatty?: unknown }).netcatty; }
});

test('local backup retains chat and attachment bytes with cloud consent off', async () => {
  const local = session();
  save([local], false);
  const backup = buildLocalVaultPayload(vault);
  assert.deepEqual(backup.aiSessions, [local]);
  assert.equal(hasMeaningfulSyncData({ ...vault, aiSessions: [local], syncedAt: 1 }), true);
  save([], false);
  await applyLocalVaultPayload(backup, { importVaultData: () => undefined }, {
    prepareConvergentRestore: async () => async () => {},
  });
  assert.equal(getAISessionsSnapshot().sessions[0].messages[0].attachments?.[0].base64Data, 'cHJpdmF0ZQ==');
});

test('chat-only data is syncable but does not suppress empty-vault recovery', () => {
  const local = { ...vault, aiSessions: [session()], syncedAt: 1 };
  assert.equal(hasMeaningfulCloudSyncData(local), true);
  assert.equal(hasCloudSyncEntityData(local), false);
  const host = { id: 'remote', label: 'Remote', hostname: 'remote.example', username: 'test', port: 22, protocol: 'ssh' as const, tags: [], os: 'linux' as const };
  for (const hosts of [[host], [host, { ...host, id: 'second' }]]) {
    assert.equal(shouldPromptCloudVaultRecovery(local, { ...vault, hosts, syncedAt: 2 }), true);
  }
  assert.equal(shouldPromptCloudVaultRecovery({ ...vault, syncedAt: 1 }, local), false);
});

test('download publishes immediately and keeps local attachment bytes on a newer message', async () => {
  save([session()]);
  const incoming = session();
  incoming.updatedAt = 3;
  incoming.messages[0].content = 'Updated';
  incoming.messages[0].attachments = [{ base64Data: '', mediaType: 'text/plain', filename: 'terminal.log', terminalSelection: true, contentUnavailable: true }];
  const payload: SyncPayload = { ...vault, aiSessions: [incoming], syncedAt: 2 };
  await applySyncPayload(payload, { importVaultData: () => undefined });
  const current = getAISessionsSnapshot().sessions[0];
  assert.equal(current.messages[0].content, 'Updated');
  assert.equal(current.messages[0].attachments?.[0].base64Data, 'cHJpdmF0ZQ==');
  assert.equal(snapshots.latestAISessionsSnapshot?.[0], current);
  assert.equal(snapshots.getPersistedAiSessionsSnapshot()[0].messages[0].content, 'Updated');
});

test('restoring an old backup without chat leaves current chats alone', async () => {
  const local = session();
  save([local], false);
  await applyLocalVaultPayload({ ...vault, syncedAt: 1 }, { importVaultData: () => undefined }, {
    prepareConvergentRestore: async () => async () => {},
  });
  assert.deepEqual(snapshots.latestAISessionsSnapshot, [local]);
  assert.deepEqual(snapshots.getPersistedAiSessionsSnapshot(), [local]);
});

test('authoritative cloud session removal stays removed in the next upload', async () => {
  save([session()]);
  await applySyncPayload({ ...vault, aiSessions: [], syncedAt: 3 }, { importVaultData: () => undefined });
  assert.deepEqual(getAISessionsSnapshot().sessions, []);
  assert.deepEqual(collectAiSessionsForSync(), []);
  assert.deepEqual((await buildCloudSyncPayload(vault, [], { collectPluginSidecars: () => undefined })).aiSessions, []);
});

test('replacement stops active turns and waits for finalizers before persisting history', async (context) => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  let hook: UseAIChatStreamingReturn;
  function Harness() {
    hook = useAIChatStreaming({ maxIterations: 1, addMessageToSession: () => {}, updateLastMessage: () => {}, updateMessageById: () => {} });
    return null;
  }
  let renderer: ReactTestRenderer;
  await act(async () => { renderer = create(React.createElement(Harness)); });
  const original = globalThis.localStorage.setItem;
  try {
    for (const remove of [false, true]) {
      const order: string[] = [];
      const controller = new AbortController();
      const local = { ...session(), messages: [...session().messages,
        { id: 'reply', role: 'assistant' as const, content: 'Partial', timestamp: 2, executionStatus: 'running' as const }] };
      save([local]);
      // Seed the per-record diff baseline so the only 'persist' marker in
      // this scenario is the final replacement write (issue #4123).
      snapshots.seedLastPersistedSessions([local]);
      hook!.abortControllersRef.current.set('chat', controller);
      await act(async () => { hook!.setStreamingForScope('chat', true); });
      Object.assign(window, { netcatty: {
        aiCattyCancelExec: async () => { order.push('cancel'); },
        aiSdkAgentCancel: async () => ({ ok: true }),
        aiSdkAgentCleanup: async () => { order.push('cleanup'); return { ok: true }; },
      } });
      const wait = context.mock.method(getAgentRuntime(), 'waitForActiveTurn', async () => {
        assert.equal(controller.signal.aborted, true);
        await new Promise(resolve => setTimeout(resolve, 0));
        snapshots.setLatestAISessionsSnapshot([{ ...local, messages: [local.messages[0],
          { ...local.messages[1], content: 'Settled', executionStatus: 'cancelled' }] }]);
        order.push('settled');
      });
      // Issue #4123: session persistence is an IndexedDB commit now; the
      // 'persist' marker fires when the record lands in the store.
      globalThis.localStorage.setItem = original;
      const idb = installFakeIndexedDb({ onOperation: (store, _op) => {
        // Both puts and deletes are persistence commits for the sessions store.
        if (store === 'sessions') order.push('persist');
      } });
      const incoming = { ...session(), updatedAt: 3, messages: [...session().messages,
        { id: 'remote', role: 'user' as const, content: 'Remote', timestamp: 3 }] };
      await applyLocalVaultPayload(remotePayload(remove ? [] : [incoming]), { importVaultData: () => undefined }, {
        prepareConvergentRestore: async () => async () => {},
      });
      await snapshots.__flushIdbWritesForTests();
      idb.restore();
      snapshots.__resetIdbPersistenceForTests();
      assert.ok(order.indexOf('cancel') < order.indexOf('settled'));
      assert.ok(order.indexOf('settled') < order.indexOf('persist'));
      assert.ok(order.includes('cleanup'));
      assert.equal(hook!.abortControllersRef.current.has('chat'), false);
      if (remove) assert.deepEqual(getAISessionsSnapshot().sessions, []);
      else assert.equal(getAISessionsSnapshot().sessions[0].messages.at(-1)?.content, 'Remote');
      wait.mock.restore();
      globalThis.localStorage.setItem = original;
      await act(async () => { hook!.setStreamingForScope('chat', false); });
    }
  } finally {
    context.mock.restoreAll(); globalThis.localStorage.setItem = original;
    delete (window as unknown as { netcatty?: unknown }).netcatty;
    await act(async () => { renderer!.unmount(); });
  }
});

test('cloud sync preserves an active trimmed conversation and its native thread', async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  let hook: UseAIChatStreamingReturn;
  function Harness() {
    hook = useAIChatStreaming({ maxIterations: 1, addMessageToSession: () => {}, updateLastMessage: () => {}, updateMessageById: () => {} });
    return null;
  }
  let renderer: ReactTestRenderer;
  await act(async () => { renderer = create(React.createElement(Harness)); });
  const calls: string[] = [];
  const controller = new AbortController();
  const messages = Array.from({ length: 501 }, (_, i) => ({ id: `m-${i}`, role: 'user' as const, content: `Message ${i}`, timestamp: i }));
  const remote = { ...session(), agentId: 'codex', messages };
  // Appending the 501st message trims the oldest message locally.
  const local = { ...remote, messages: messages.slice(-500), externalSessionId: 'native-thread' };
  save([local]);
  hook!.abortControllersRef.current.set('chat', controller);
  await act(async () => { hook!.setStreamingForScope('chat', true); });
  Object.assign(window, { netcatty: {
    aiCattyCancelExec: async () => { calls.push('cancel'); },
    aiSdkAgentCancel: async () => { calls.push('sdk-cancel'); return { ok: true }; },
    aiSdkAgentCleanup: async () => { calls.push('cleanup'); return { ok: true }; },
  } });
  try {
    for (const incoming of [[remote], []]) {
      await applySyncPayload(remotePayload(incoming), { importVaultData: () => undefined });
      assert.equal(controller.signal.aborted, false);
      assert.deepEqual(calls, []);
      assert.deepEqual(getAISessionsSnapshot().sessions, [local]);
      assert.equal(snapshots.getPersistedAiSessionsSnapshot()[0].externalSessionId, 'native-thread');
    }
  } finally {
    hook!.abortControllersRef.current.delete('chat');
    await act(async () => { hook!.setStreamingForScope('chat', false); renderer!.unmount(); });
    delete (window as unknown as { netcatty?: unknown }).netcatty;
  }
});

test('local restore replaces later sessions and later turns with the backup snapshot', async () => {
  const backedUp = session();
  const later = { ...session(), updatedAt: 3, messages: [...session().messages,
    { id: 'later', role: 'assistant' as const, content: 'After backup', timestamp: 3 }] };
  save([later, { ...session(), id: 'created-after-backup' }]);
  await applyLocalVaultPayload({ ...vault, aiSessions: [backedUp], syncedAt: 1 }, { importVaultData: () => undefined }, {
    prepareConvergentRestore: async () => async () => {},
  });
  assert.deepEqual(getAISessionsSnapshot().sessions, [backedUp]);
  await applyLocalVaultPayload({ ...vault, aiSessions: [], syncedAt: 1 }, { importVaultData: () => undefined }, {
    prepareConvergentRestore: async () => async () => {},
  });
  assert.deepEqual(getAISessionsSnapshot().sessions, []);
});

test('cloud downloads respect local chat opt-in while still applying vault data', async () => {
  save([], false);
  let vaultImports = 0;
  const downloaded = { ...vault, aiSessions: [session()], syncedAt: 2 };
  await applySyncPayload(downloaded, { importVaultData: () => { vaultImports++; } });
  assert.equal(vaultImports, 1);
  assert.deepEqual(snapshots.latestAISessionsSnapshot, []);
  assert.deepEqual(snapshots.getPersistedAiSessionsSnapshot(), []);
  save([], true);
  await applySyncPayload(downloaded, { importVaultData: () => { vaultImports++; } });
  assert.equal(vaultImports, 2);
  assert.equal(snapshots.latestAISessionsSnapshot?.[0].id, 'chat');
});

test('enabling sync imports existing cloud chats before an empty local list can be uploaded', async () => {
  save([], false);
  let loads = 0;
  await setAiSessionsSyncPreference(true, async () => {
    loads++;
    assert.equal(collectAiSessionsForSync(), undefined);
    return [remotePayload([session()])];
  });
  assert.equal(loads, 1);
  assert.equal(collectAiSessionsForSync()?.[0].id, 'chat');
  assert.equal(getAISessionsSnapshot().sessions[0].id, 'chat');
  await setAiSessionsSyncPreference(false, async () => { throw new Error('Disable must not load'); });
  assert.equal(collectAiSessionsForSync(), undefined);
});

test('an unsuccessful initial cloud read leaves chat sync disabled and local history unchanged', async () => {
  save([], false);
  await assert.rejects(setAiSessionsSyncPreference(true, async () => { throw new Error('offline'); }), /offline/);
  assert.equal(collectAiSessionsForSync(), undefined);
  assert.deepEqual(snapshots.latestAISessionsSnapshot, []);
});

test('enabling from multiple mirrored providers retains the newer turns from either copy', async () => {
  save([], false);
  const newer = session();
  newer.updatedAt = 3;
  newer.messages.push({ id: 'new-turn', role: 'assistant', content: 'Newer provider turn', timestamp: 3 });
  await setAiSessionsSyncPreference(true, async () => [remotePayload([newer]), remotePayload([session()])]);
  assert.deepEqual(collectAiSessionsForSync()?.[0].messages.map((message) => message.id), ['message', 'new-turn']);
});

test('initial enable retains local-only chats but respects remote deletions and preservation', async () => {
  const localOnly = { ...session(), id: 'local-only' };
  save([localOnly], false);
  await setAiSessionsSyncPreference(true, async () => [remotePayload([session()])]);
  assert.deepEqual(collectAiSessionsForSync()?.map(item => item.id).sort(), ['chat', 'local-only']);
  const removed = withSyncReliabilityMeta(remotePayload([]), remotePayload([session()]), { now: 3 });
  for (const preserve of [false, true]) {
    save([session(), localOnly], false);
    await setAiSessionsSyncPreference(true, async () => [removed, remotePayload([session()])], preserve);
    assert.deepEqual(collectAiSessionsForSync()?.map(item => item.id).sort(), preserve ? ['chat', 'local-only'] : ['local-only']);
  }
});

test('backup rollback resets the native thread that still contains later turns', async () => {
  const cleanups: string[] = [];
  Object.assign(window, { netcatty: { aiSdkAgentCleanup: async (id: string) => { cleanups.push(id); return { ok: true }; } } });
  const backedUp = { ...session(), agentId: 'codex', externalSessionId: 'native-thread' };
  save([{ ...backedUp, updatedAt: 4, messages: [...backedUp.messages,
    { id: 'later', role: 'assistant', content: 'After backup', timestamp: 4 }] }]);
  await applyLocalVaultPayload(remotePayload([backedUp]), { importVaultData: () => undefined }, {
    prepareConvergentRestore: async () => async () => {},
  });
  const restored = getAISessionsSnapshot().sessions[0];
  assert.equal(restored.externalSessionId, undefined);
  assert.deepEqual(restored.messages, backedUp.messages);
  assert.deepEqual(cleanups, ['chat']);
  delete (window as unknown as { netcatty?: unknown }).netcatty;
});

test('cloud restore never resumes a source device SDK thread, and preserves matching local threads', async () => {
  const local = { ...session(), externalSessionId: 'local-native-thread' };
  save([local]);
  const incoming = { ...session(), updatedAt: 3, externalSessionId: 'remote-native-thread' };
  const fresh = { ...incoming, id: 'new-chat' };
  await applySyncPayload({ ...vault, aiSessions: [incoming, fresh], syncedAt: 2 }, { importVaultData: () => undefined });
  const current = getAISessionsSnapshot().sessions;
  assert.equal(current.find((s) => s.id === 'chat')?.externalSessionId, 'local-native-thread');
  assert.equal(current.find((s) => s.id === 'new-chat')?.externalSessionId, undefined);
});

test('applying a completed sync preserves chats created, edited or deleted after capture', async () => {
  const idb = installFakeIndexedDb();
  try {
    const original = ['common', 'deleted-locally', 'changed-locally', 'deleted-remotely'].map(id => ({ ...session(), id }));
    save(original);
    snapshots.writeSessionsForStorage(original);
    const aiSessionBaseline = collectAiSessionsForSync()!;
    const current = [
      original[0],
      { ...original[2], title: 'Changed during sync', titleUpdatedAt: 5, updatedAt: 5 },
      original[3],
      { ...session(), id: 'added-locally' },
    ];
    save(current);
    snapshots.writeSessionsForStorage(current, { deletedSessionIds: ['deleted-locally'] });
    const incoming = [...aiSessionBaseline.slice(0, 2), { ...session(), id: 'added-remotely' }];
    await applySyncPayload(remotePayload(incoming), { importVaultData: () => undefined }, { aiSessionBaseline });
    await snapshots.__flushIdbWritesForTests();
    const expected = ['added-locally', 'added-remotely', 'changed-locally', 'common'];
    assert.deepEqual(getAISessionsSnapshot().sessions.map(chat => chat.id).sort(), expected);
    assert.deepEqual(idb.db.dumpStore('sessions').map(s => (s as AISession).id).sort(), expected);
  } finally {
    idb.restore();
  }
});

test('cloud chats carry a historical scope label but preserve bindings and unchanged native transcripts', async () => {
  const local = { ...session(), scope: { type: 'terminal' as const, targetId: 'on-this-device', hostIds: ['local-host'] },
    scopeOrigin: { type: 'workspace' as const, hostIds: ['original-host'] }, externalSessionId: 'native-thread' };
  save([local]);
  const incoming = {
    ...local,
    scope: { type: 'workspace' as const, targetId: 'on-the-other-device' },
    scopeLabel: 'Production workspace',
    scopeDangling: true,
    updatedAt: 4,
    messages: local.messages.map(message => ({ ...message, updatedAt: 4 })),
  };
  await applySyncPayload(remotePayload([incoming, { ...incoming, id: 'new' }]), { importVaultData: () => undefined });
  const sessions = getAISessionsSnapshot().sessions;
  assert.deepEqual(sessions.find(chat => chat.id === 'chat')?.scope, local.scope);
  assert.equal(sessions.find(chat => chat.id === 'chat')?.externalSessionId, 'native-thread');
  assert.deepEqual(sessions.find(chat => chat.id === 'new')?.scope, local.scopeOrigin);
  assert.equal(sessions.find(chat => chat.id === 'new')?.scopeDangling, undefined);
  assert.equal(sessions.find(chat => chat.id === 'new')?.scopeLabel, incoming.scopeLabel);
  assert.ok(collectAiSessionsForSync()!.every(chat => !chat.scope.targetId && !chat.scopeDangling));
  assert.deepEqual(collectAiSessionsForSync()!.find(chat => chat.id === 'chat')?.scope, local.scopeOrigin);
});

test('changed remote transcript resets the local native SDK thread before continuing', async () => {
  const cleanups: string[] = [];
  Object.assign(window, { netcatty: { aiSdkAgentCleanup: async (id: string) => { cleanups.push(id); return { ok: true }; } } });
  save([{ ...session(), agentId: 'codex', externalSessionId: 'local-native-thread' }]);
  const incoming = { ...session(), agentId: 'codex', updatedAt: 3, externalSessionId: 'remote-native-thread' };
  incoming.messages.push({ id: 'remote-turn', role: 'user', content: 'Added on another device', timestamp: 3 });
  await applySyncPayload({ ...vault, aiSessions: [incoming], syncedAt: 2 }, { importVaultData: () => undefined });
  assert.deepEqual(cleanups, ['chat']);
  assert.equal(getAISessionsSnapshot().sessions[0].externalSessionId, undefined);
  assert.equal(getAISessionsSnapshot().sessions[0].messages.at(-1)?.content, 'Added on another device');
  delete (window as unknown as { netcatty?: unknown }).netcatty;
});

test('a downloaded transcript reset keeps local attachment bytes for surviving messages', async () => {
  const idb = installFakeIndexedDb();
  try {
    const original = session();
    const local: AISession = {
      ...original,
      updatedAt: 4,
      messages: [...original.messages, { id: 'removed', role: 'assistant', content: 'Discarded turn', timestamp: 4 }],
    };
    save([local]);
    snapshots.writeSessionsForStorage([local]);
    await snapshots.__flushIdbWritesForTests();
    const [incoming] = stripAiSessionPayloadForSync([{
      ...original,
      historyReset: { at: 5, id: 'backup-restore' },
      messages: [{ ...original.messages[0], content: 'Restored request' }],
    }]);
    assert.equal(incoming.messages[0].attachments?.[0].base64Data, '');

    await applySyncPayload(remotePayload([incoming]), { importVaultData: () => undefined });
    await snapshots.__flushIdbWritesForTests();

    const [persisted] = idb.db.dumpStore('sessions') as AISession[];
    assert.deepEqual(persisted.messages.map(message => [message.id, message.content]), [
      ['message', 'Restored request'],
    ]);
    assert.deepEqual(persisted.messages[0].attachments, original.messages[0].attachments);
    assert.deepEqual(persisted.historyReset, incoming.historyReset);
  } finally {
    idb.restore();
  }
});

test('cloud apply keeps receiver workspaceNameSnapshot when workspace binding is unchanged and drops it on rebind', async () => {
  const local: AISession = {
    ...session(),
    id: 'ws-chat',
    scope: { type: 'workspace', targetId: 'ws-1', hostIds: ['h-1'] },
    workspaceNameSnapshot: 'Prod Cluster (this Mac)',
    updatedAt: 10,
  };
  save([local]);

  // Never uploaded to cloud.
  const uploaded = await buildCloudSyncPayload(vault, [], { collectPluginSidecars: () => undefined });
  assert.equal(Object.hasOwn(uploaded.aiSessions?.[0] ?? {}, 'workspaceNameSnapshot'), false);

  // Newer remote update on the same workspace (stripped by remote device, or even
  // carrying a foreign snapshot that must be stripped on apply) keeps local name.
  const remoteSameWs: AISession = {
    ...local,
    updatedAt: 20,
    title: 'Updated title from peer',
    workspaceNameSnapshot: 'Peer stale name',
  };
  await applySyncPayload({ ...vault, aiSessions: [remoteSameWs], syncedAt: 20 }, { importVaultData: () => undefined });
  const afterSameWs = getAISessionsSnapshot().sessions.find((s) => s.id === 'ws-chat');
  assert.equal(afterSameWs?.title, 'Updated title from peer');
  assert.equal(afterSameWs?.workspaceNameSnapshot, 'Prod Cluster (this Mac)');

  // Newer remote update that rebinds to another workspace drops the old local name.
  const remoteRebound: AISession = {
    ...local,
    updatedAt: 30,
    scope: { type: 'workspace', targetId: 'ws-2', hostIds: ['h-2'] },
    workspaceNameSnapshot: undefined,
  };
  await applySyncPayload({ ...vault, aiSessions: [remoteRebound], syncedAt: 30 }, { importVaultData: () => undefined });
  const afterRebound = getAISessionsSnapshot().sessions.find((s) => s.id === 'ws-chat');
  assert.equal(afterRebound?.scope.targetId, 'ws-2');
  assert.equal(afterRebound?.workspaceNameSnapshot, undefined);
});
