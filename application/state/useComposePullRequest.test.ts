import assert from 'node:assert/strict';
import test from 'node:test';
import React from 'react';
import { act, create, type ReactTestRenderer } from 'react-test-renderer';
import type { TerminalGitHead } from '../../domain/terminalGitHead';
import type { TerminalPullRequestResult } from '../../domain/terminalPullRequest';
import { terminalCwdStore } from './terminalCwdStore';
import { createTerminalDirectoryController } from './terminalDirectoryController';
import { registerTerminalDirectory } from './terminalDirectoryRegistry';
import { useComposePullRequest } from './useComposePullRequest';

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

test('PR lookup rejects stale branch and worktree results and refreshes only while visible', async t => {
  let now = 0;
  t.mock.method(performance, 'now', () => now);
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const advance = (ms: number) => act(async () => {
    now += ms;
    t.mock.timers.tick(ms);
  });
  const calls: { args: string[]; resolve: (value: TerminalPullRequestResult) => void }[] = [];
  const win = Object.assign(new EventTarget(), { netcatty: {
    readLocalSessionGitPullRequest: (...args: string[]) => new Promise<TerminalPullRequestResult>(resolve => calls.push({ args, resolve })),
  } });
  const doc = Object.assign(new EventTarget(), { visibilityState: 'visible' });
  const globals = { window: win, document: doc };
  const original = Object.keys(globals).map(key => [key, Object.getOwnPropertyDescriptor(globalThis, key)] as const);
  for (const [key, value] of Object.entries(globals)) Object.defineProperty(globalThis, key, { configurable: true, value });

  const sessionId = 'git-pr-test';
  const backendId = 'local';
  let cwd = '/repo';
  const controller = createTerminalDirectoryController({
    sessionId, localPosixSessionId: backendId, isCurrent: () => true, isReady: () => true,
    io: { cwd: async () => cwd, list: async () => ({ entries: [], home: null }), realpath: async value => value, write() {} },
    publish: value => terminalCwdStore.setCwd(sessionId, value, 'backend-strict'),
  });
  const unregister = registerTerminalDirectory(sessionId, controller);
  const scope = () => ({ controller, sessionId, backendId, cwd });
  type Props = { scope: ReturnType<typeof scope>; head: TerminalGitHead };
  let result: ReturnType<typeof useComposePullRequest>['result'];
  const currentResult = () => result;
  function Harness(props: Props) {
    result = useComposePullRequest(props.scope, props.head).result;
    return null;
  }
  let renderer: ReactTestRenderer;
  t.after(async () => {
    await act(async () => renderer?.unmount());
    unregister();
    terminalCwdStore.setCwd(sessionId, null);
    for (const [key, descriptor] of original) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    }
  });
  terminalCwdStore.setCwd(sessionId, cwd, 'osc7');
  const initial = { scope: scope(), head: { kind: 'branch', name: 'first', worktreeRoot: cwd } } as const;
  await act(async () => { renderer = create(React.createElement(Harness, initial)); });
  await advance(0);
  assert.deepEqual(calls[0].args, [backendId, '/repo', '/repo', 'first']);

  await act(async () => renderer.update(React.createElement(Harness, { ...initial, head: { ...initial.head, name: 'second' } })));
  await advance(0);
  assert.deepEqual(calls[1].args, [backendId, '/repo', '/repo', 'second']);
  assert.equal(currentResult()?.kind, 'loading');
  await act(async () => calls[0].resolve({ kind: 'pull-request', number: 1, draft: true, url: 'https://github.com/test/project/pull/1' }));
  assert.equal(currentResult()?.kind, 'loading');

  cwd = '/another';
  terminalCwdStore.setCwd(sessionId, cwd, 'osc7');
  const next = { scope: scope(), head: { ...initial.head, worktreeRoot: cwd } };
  await act(async () => renderer.update(React.createElement(Harness, next)));
  await advance(0);
  assert.deepEqual(calls[2].args, [backendId, '/another', '/another', 'first']);
  await act(async () => calls[2].resolve({ kind: 'none' }));
  await act(async () => calls[1].resolve({ kind: 'unavailable' }));
  assert.equal(currentResult()?.kind, 'none');

  doc.visibilityState = 'hidden';
  doc.dispatchEvent(new Event('visibilitychange'));
  await advance(60_000);
  assert.equal(calls.length, 3);
  doc.visibilityState = 'visible';
  doc.dispatchEvent(new Event('visibilitychange'));
  await advance(350);
  await act(async () => calls[3].resolve({ kind: 'offline' }));
  assert.equal(currentResult()?.kind, 'offline');
  win.dispatchEvent(new Event('online'));
  await advance(2000);
  await act(async () => calls[4].resolve({ kind: 'none' }));
  assert.equal(currentResult()?.kind, 'none');
  await act(async () => renderer.update(React.createElement(Harness, { ...next, head: { kind: 'detached', worktreeRoot: cwd, hash: 'abcd' } })));
  assert.equal(currentResult(), null);
  await advance(60_000);
  assert.equal(calls.length, 5);
});
