import assert from 'node:assert/strict';
import test from 'node:test';
import React from 'react';
import { act, create, type ReactTestRenderer } from 'react-test-renderer';
import type { TerminalGitChangesResult } from '../../domain/terminalGitChanges';
import { createTerminalDirectoryController } from './terminalDirectoryController';
import { observeTerminalDirectory, refreshObservedTerminalDirectory, registerTerminalDirectory } from './terminalDirectoryRegistry';
import { terminalCwdStore } from './terminalCwdStore';
import { useComposeGitChanges } from './useComposeGitChanges';

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

test('Git Changes never shows a previous worktree result and refreshes only when visible', async t => {
  let now = 0;
  t.mock.method(performance, 'now', () => now);
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const advance = (ms: number) => act(async () => {
    now += ms;
    t.mock.timers.tick(ms);
  });
  const id = 'git-changes-test';
  const backendId = 'local-pty';
  const calls: { cwd: string; root: string; refresh: boolean; resolve: (result: TerminalGitChangesResult) => void }[] = [];
  const doc = Object.assign(new EventTarget(), { visibilityState: 'visible' });
  const globals = { document: doc, window: { netcatty: {
    readLocalSessionGitChanges: (_id: string, cwd: string, root: string, refresh: boolean) =>
      new Promise<TerminalGitChangesResult>(resolve => {
        assert.equal(_id, backendId);
        calls.push({ cwd, root, refresh, resolve });
      }),
  } } };
  const previous = Object.keys(globals).map(key => [key, Object.getOwnPropertyDescriptor(globalThis, key)] as const);
  for (const [key, value] of Object.entries(globals)) Object.defineProperty(globalThis, key, { configurable: true, value });

  let cwd = '/old/child';
  const controller = createTerminalDirectoryController({
    sessionId: id, localPosixSessionId: backendId, isCurrent: () => true, isReady: () => true,
    io: { cwd: async () => cwd, list: async () => ({ entries: [], home: null }), realpath: async value => value, write() {} },
    publish: value => terminalCwdStore.setCwd(id, value, 'backend-strict'),
  });
  const unregister = registerTerminalDirectory(id, controller);
  const stopObserving = observeTerminalDirectory(id);
  const scope = () => ({ sessionId: id, controller, backendId, cwd });
  let result: ReturnType<typeof useComposeGitChanges>;
  function Harness(props: { scope: ReturnType<typeof scope>; root?: string }) {
    result = useComposeGitChanges(props.scope, props.root);
    return null;
  }
  let renderer: ReactTestRenderer;
  t.after(async () => {
    await act(async () => renderer?.unmount());
    stopObserving(); unregister(); terminalCwdStore.setCwd(id, null);
    for (const [key, descriptor] of previous) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    }
  });
  terminalCwdStore.setCwd(id, cwd, 'osc7');
  const firstScope = scope();
  await act(async () => { renderer = create(React.createElement(Harness, { scope: firstScope, root: '/old' })); });
  assert.deepEqual(result!, { kind: 'loading' });
  await advance(0);
  assert.equal(calls.length, 1);
  assert.deepEqual([calls[0].cwd, calls[0].root], ['/old/child', '/old']);

  cwd = '/other';
  terminalCwdStore.setCwd(id, cwd, 'osc7');
  const nextScope = scope();
  await act(async () => renderer.update(React.createElement(Harness, { scope: nextScope, root: '/other' })));
  assert.deepEqual(result!, { kind: 'loading' });
  await advance(0);
  assert.equal(calls.length, 2);
  assert.equal(calls[1].root, '/other');
  const clean = { kind: 'summary', files: 0, additions: 0, deletions: 0 } as const;
  await act(async () => calls[1].resolve(clean));
  await act(async () => calls[0].resolve({ kind: 'summary', files: 9, additions: 9, deletions: 9 }));
  assert.deepEqual(result!, clean);

  // External file edits or branch changes have no terminal-output event.
  await advance(9999);
  assert.equal(calls.length, 2);
  await advance(1);
  assert.equal(calls.length, 3);
  assert.equal(calls[2].refresh, false);
  const changed = { kind: 'summary', files: 1, additions: 2, deletions: 1 } as const;
  await act(async () => calls[2].resolve(changed));
  assert.deepEqual(result!, changed);

  doc.visibilityState = 'hidden';
  doc.dispatchEvent(new Event('visibilitychange'));
  await act(async () => { refreshObservedTerminalDirectory(id); });
  await advance(10_000);
  assert.equal(calls.length, 3);
  doc.visibilityState = 'visible';
  doc.dispatchEvent(new Event('visibilitychange'));
  await advance(0);
  assert.equal(calls.length, 4);
  assert.equal(calls[3].refresh, true);
  await act(async () => calls[3].resolve({ kind: 'unavailable' }));
  assert.deepEqual(result!, { kind: 'unavailable' });
  await act(async () => { refreshObservedTerminalDirectory(id); });
  await advance(999);
  assert.equal(calls.length, 4);
  await advance(1);
  assert.equal(calls.length, 5);
  assert.equal(calls[4].refresh, true);
  await act(async () => calls[4].resolve(clean));
  assert.deepEqual(result!, clean);
  await act(async () => renderer.update(React.createElement(Harness, { scope: nextScope })));
  assert.equal(result!, null);
});
