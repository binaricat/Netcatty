import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createElement as h, useEffect } from 'react';
import { bindEnvironment, registerHostReactView } from './runtime.mjs';
import { viewOperations } from './view-operations.mjs';

test('operation discovery follows cancellable SDK declarations, including nested namespaces', () => {
  assert.deepEqual(
    viewOperations(`
    interface PluginContext { readonly recordings: Recorder }
    interface Recorder { readonly preview: Preview; readonly self: Recorder; stop(): Promise<void> }
    interface Preview { start(x: string, signal?: CancellationToken): Promise<number>; release(): void }
  `),
    { recordings: { preview: { start: true } } },
  );
});

test('one mount closing blocks new calls through its own props, preserving sibling, shared work and cleanup', async () => {
  const operations = viewOperations(readFileSync(new URL('../../src/index.ts', import.meta.url), 'utf8'));
  let receive;
  const views = {
    postMessage() {},
    onDidReceiveMessage(_, cb) {
      receive = cb;
      return {
        dispose() {
          receive = null;
        },
      };
    },
  };
  const calls = [];
  const pending = Promise.withResolvers();
  const vault = Object.freeze({
    async execHostCommand(name, token) {
      assert.equal(this, vault);
      calls.push([name, token]);
    },
    probeHost: () => pending.promise,
    sftp: Object.freeze({ listDir: () => Promise.resolve([]) }),
    release: () => calls.push('released'),
  });
  const network = { connect: () => Promise.resolve(1) };
  const api = Object.freeze({ views, vault, network, storage: {} });
  bindEnvironment(views, {}, undefined, api, operations);
  let current;
  const cleanup = [];
  function Page({ service, alias, other }) {
    assert.equal(alias, service);
    assert.equal(other, vault);
    current = service;
    useEffect(
      () => () => {
        cleanup.push(service.vault.execHostCommand('cleanup'));
        service.vault.release();
      },
      [service],
    );
    return null;
  }
  const reg = registerHostReactView(views, 'demo', () => h(Page, { service: api, alias: api, other: vault }));
  const send = (kind, id, props) => receive({ kind: 'host-ui.' + kind, instanceId: id, ...props });
  try {
    send('open', 'a');
    const first = current;
    assert.notEqual(first, api);
    assert.equal(first.storage, api.storage);
    assert.equal(first.views, api.views);
    assert.deepEqual(Object.keys(first), Object.keys(api));
    send('viewport', 'a', { width: 800, height: 600 });
    assert.equal(current, first);
    const shared = first.vault.probeHost();
    assert.equal(shared, pending.promise);
    send('open', 'b');
    const second = current;
    assert.notEqual(first, second);
    const token = {};
    send('visibility', 'a', { visible: false });
    await first.vault.execHostCommand('hidden', token);
    send('close', 'a');
    await Promise.all(cleanup);
    assert.deepEqual(calls, [['hidden', token], ['cleanup', undefined], 'released']);
    assert.equal(second.vault.probeHost(), shared);
    pending.resolve(17);
    assert.equal(await shared, 17);
    const closed = { name: 'AbortError' };
    await assert.rejects(first.vault.execHostCommand('stale'), closed);
    await assert.rejects(first.vault.probeHost(), closed);
    await assert.rejects(first.vault.sftp.listDir(), closed);
    await assert.rejects(first.network.connect(), closed);
    await api.vault.execHostCommand('background');
    await second.vault.execHostCommand('sibling');
    assert.equal(await second.network.connect(), 1);
    send('open', 'a');
    assert.notEqual(current, first);
    await current.vault.execHostCommand('reopened');
    await assert.rejects(first.vault.execHostCommand('old'), closed);
    assert.deepEqual(calls.slice(3), [
      ['background', undefined],
      ['sibling', undefined],
      ['reopened', undefined],
    ]);
  } finally {
    reg.dispose();
    await Promise.all(cleanup);
  }
  assert.equal(cleanup.length, 3);
  assert.equal(receive, null);
  await assert.rejects(current.network.connect(), { name: 'AbortError' });
});

test('a failed view releases its scope even while the error remains on screen', async (t) => {
  const updates = [];
  let receive, api;
  const views = {
    postMessage(_, update) {
      updates.push(update);
    },
    onDidReceiveMessage(_, callback) {
      receive = callback;
      return {
        dispose() {
          receive = null;
        },
      };
    },
  };
  const base = { views, pool: { read: () => Promise.resolve(1) } };
  bindEnvironment(views, {}, undefined, base, { pool: { read: true } });
  const error = new Error('fixture failed');
  const errors = t.mock.method(console, 'error', () => {});
  let broken = false;
  function Page({ owner }) {
    if (broken) throw error;
    api = owner;
    return null;
  }
  const reg = registerHostReactView(views, 'broken', () => h(Page, { owner: base }));
  try {
    const instanceId = 'a';
    receive({ kind: 'host-ui.open', instanceId });
    assert.equal(await api.pool.read(), 1);
    broken = true;
    receive({ kind: 'host-ui.viewport', instanceId, width: 900, height: 600 });
    assert.equal(errors.mock.calls[0]?.arguments[0], error);
    assert.match(JSON.stringify(updates), /Plugin view could not be rendered/);
    await assert.rejects(api.pool.read(), { name: 'AbortError' });
    assert.equal(await base.pool.read(), 1);
  } finally {
    reg.dispose();
  }
});
