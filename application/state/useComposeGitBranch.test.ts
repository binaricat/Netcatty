import assert from 'node:assert/strict';
import test from 'node:test';
import React from 'react';
import { act, create, type ReactTestRenderer } from 'react-test-renderer';
import type { TerminalGitHeadResult } from '../../domain/terminalGitHead';
import { useComposeGitBranch } from './useComposeGitBranch';
import { createTerminalDirectoryController } from './terminalDirectoryController';
import { observeTerminalDirectory, refreshObservedTerminalDirectory, registerTerminalDirectory } from './terminalDirectoryRegistry';
import { terminalCwdStore } from './terminalCwdStore';

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

test('Git chip follows confirmed cwd and ignores an old worktree result', async t => {
  const id = 'git-chip-test';
  const calls: { id: string; cwd: string; resolve: (head: TerminalGitHeadResult) => void }[] = [];
  const previousWindow = Object.getOwnPropertyDescriptor(globalThis, 'window');
  Object.defineProperty(globalThis, 'window', { configurable: true, value: {
    netcatty: { readLocalSessionGitHead: (backendId: string, cwd: string) => new Promise<TerminalGitHeadResult>(resolve => {
      calls.push({ id: backendId, cwd, resolve });
    }) },
  } });
  const controller = createTerminalDirectoryController({
    sessionId: id, localPosixSessionId: 'local-pty', isCurrent: () => true, isReady: () => true,
    io: { cwd: async () => '/other', list: async () => ({ entries: [], home: null }), realpath: async value => value, write() {} },
    publish: cwd => terminalCwdStore.setCwd(id, cwd, 'backend-strict'),
  });
  const unregister = registerTerminalDirectory(id, controller);
  const stopObserving = observeTerminalDirectory(id);
  let root!: ReactTestRenderer;
  let head: ReturnType<typeof useComposeGitBranch>['head'];
  function Harness() { head = useComposeGitBranch(id).head; return null; }
  const waitForCalls = async (count: number) => {
    for (let i = 0; calls.length < count && i < 100; i++) await new Promise(resolve => setTimeout(resolve, 10));
    assert.equal(calls.length, count);
  };
  t.after(async () => {
    await act(async () => { root?.unmount(); });
    stopObserving(); unregister(); terminalCwdStore.setCwd(id, null);
    if (previousWindow) Object.defineProperty(globalThis, 'window', previousWindow);
    else Reflect.deleteProperty(globalThis, 'window');
  });
  terminalCwdStore.setCwd(id, '/old', 'inferred');
  await act(async () => { root = create(React.createElement(Harness)); });
  assert.equal(head!, null);
  assert.deepEqual(calls, []);
  await act(async () => { terminalCwdStore.setCwd(id, '/old', 'osc7'); });
  await waitForCalls(1);
  assert.equal(calls[0].id, 'local-pty');
  assert.equal(calls[0].cwd, '/old');
  await act(async () => { terminalCwdStore.setCwd(id, '/other', 'osc7'); });
  await waitForCalls(2);
  await act(async () => { calls[1].resolve({ kind: 'branch', name: 'current', worktreeRoot: '/other' }); });
  await act(async () => { calls[0].resolve({ kind: 'branch', name: 'old', worktreeRoot: '/old' }); });
  assert.deepEqual(head!, { kind: 'branch', name: 'current', worktreeRoot: '/other' });
  refreshObservedTerminalDirectory(id);
  await waitForCalls(3);
  await act(async () => { calls[2].resolve({ kind: 'detached', hash: '123abcd', worktreeRoot: '/other' }); });
  assert.deepEqual(head!, { kind: 'detached', hash: '123abcd', worktreeRoot: '/other' });
  await act(async () => { terminalCwdStore.setCwd(id, null); });
  assert.equal(head!, null);
});
