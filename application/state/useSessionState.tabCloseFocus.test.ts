import assert from 'node:assert/strict';
import test from 'node:test';
import React, { act } from 'react';
import { createRoot } from 'react-dom/client';
import { JSDOM } from 'jsdom';
import { createLocalShellHost } from '../../domain/localShellHost';
import { activeTabStore } from './activeTabStore';
import { useSessionState } from './useSessionState';

async function mountSessionState(t: test.TestContext) {
  const dom = new JSDOM('<div id="root"></div>', { url: 'http://localhost' });
  const globals = {
    window: dom.window,
    document: dom.window.document,
    localStorage: dom.window.localStorage,
    CustomEvent: dom.window.CustomEvent,
    Event: dom.window.Event,
    IS_REACT_ACT_ENVIRONMENT: true,
  };
  const previous = new Map<string, PropertyDescriptor | undefined>();
  for (const [key, value] of Object.entries(globals)) {
    previous.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, value });
  }
  const root = createRoot(document.getElementById('root')!);
  let latestState!: ReturnType<typeof useSessionState>;

  function Probe() {
    latestState = useSessionState({ persistSessionRestore: false });
    return null;
  }

  activeTabStore.setActiveTabId('vault', { recordPrevious: false });
  await act(async () => {
    root.render(React.createElement(React.StrictMode, null, React.createElement(Probe)));
  });

  t.after(async () => {
    await act(async () => root.unmount());
    // Reset activeTabStore while DOM globals are still live and flush any
    // queued notification before closing JSDOM so notifyRafId is cleared.
    activeTabStore.setActiveTabId('vault', { recordPrevious: false });
    await new Promise<void>((resolve) => {
      if (typeof requestAnimationFrame === 'function') {
        requestAnimationFrame(() => resolve());
      } else {
        dom.window.setTimeout(resolve, 0);
      }
    });
    dom.window.close();
    for (const [key, descriptor] of previous) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    }
  });

  return () => latestState;
}

test('converting a standalone tab keeps the live session, tab position and focus', async (t) => {
  const getState = await mountSessionState(t);
  let first = '';
  let target = '';
  let last = '';
  await act(async () => {
    first = getState().createLocalTerminal();
    target = getState().createLocalTerminal({ shellName: 'Build shell' });
    last = getState().createLocalTerminal();
  });
  await act(async () => { getState().updateSessionStatus(target, 'connected'); });
  const before = getState().sessions;
  await act(async () => {
    getState().convertSessionToWorkspace(target);
    getState().convertSessionToWorkspace(target);
  });
  assert.equal(getState().workspaces.length, 1);
  const [workspace] = getState().workspaces;
  assert.equal(workspace.root.type, 'pane');
  assert.equal(workspace.root.sessionId, target);
  assert.equal(workspace.focusedSessionId, target);
  assert.deepEqual(getState().sessions, before.map(session =>
    session.id === target ? { ...session, workspaceId: workspace.id } : session));
  assert.deepEqual(getState().orderedTabs, [first, workspace.id, last]);
  assert.equal(activeTabStore.getActiveTabId(), workspace.id);

  // A reordered editor tab must keep its place alongside terminal tabs.
  const editor = 'editor:test';
  await act(async () => { getState().reorderTabs(editor, last, 'before', [editor]); });
  await act(async () => { getState().convertSessionToWorkspace(last); });
  const secondWorkspace = getState().workspaces[1];
  assert.deepEqual(getState().getOrderedWorkTabs([editor]), [first, workspace.id, editor, secondWorkspace.id]);
});

test('useSessionState issue #4249 scenario 1: repeated close focuses C -> B -> A -> vault', async (t) => {
  const getState = await mountSessionState(t);

  let a = '';
  let b = '';
  let c = '';
  await act(async () => { a = getState().createLocalTerminal(); });
  await act(async () => { b = getState().createLocalTerminal(); });
  await act(async () => { c = getState().createLocalTerminal(); });
  assert.equal(activeTabStore.getActiveTabId(), c);

  await act(async () => { getState().closeSession(c); });
  assert.equal(activeTabStore.getActiveTabId(), b);

  await act(async () => { getState().closeSession(b); });
  assert.equal(activeTabStore.getActiveTabId(), a);

  await act(async () => { getState().closeSession(a); });
  assert.equal(activeTabStore.getActiveTabId(), 'vault');
});

test('layout-only conversion keeps terminal identities while panes can be added and closed individually', async (t) => {
  const getState = await mountSessionState(t);
  let source = '';
  await act(async () => { source = getState().createLocalTerminal({ shellName: 'Original shell' }); });
  await act(async () => { getState().convertSessionToWorkspace(source, 'layout-only'); });
  const [split] = getState().workspaces;
  assert.equal(split.layoutOnly, true);
  assert.equal(split.viewMode, 'split');
  assert.equal(split.focusedSessionId, source);
  await act(async () => { getState().appendLocalTerminalToWorkspace(split.id, { shellName: 'Second shell' }); });
  const added = getState().sessions.find(session => session.id !== source)!;
  assert.ok(added);
  assert.notEqual(added.id, source);
  assert.equal(added.workspaceId, split.id);
  await act(async () => { getState().closeSession(added.id); });
  assert.deepEqual(getState().sessions.map(session => session.id), [source]);
  assert.equal(getState().workspaces[0].layoutOnly, true);
});

for (const rootView of ['vault', 'sftp'] as const) {
  test(`useSessionState issue #4249 scenario 2 (${rootView}): clicking ${rootView} then closing C -> B -> A stays on terminals until last tab`, async (t) => {
    const getState = await mountSessionState(t);

    let a = '';
    let b = '';
    let c = '';
    await act(async () => { a = getState().createLocalTerminal(); });
    await act(async () => { b = getState().createLocalTerminal(); });
    await act(async () => { c = getState().createLocalTerminal(); });

    // User clicks Vaults/SFTP once, then clicks back to rightmost terminal C.
    await act(async () => { getState().setActiveTabId(rootView); });
    await act(async () => { getState().setActiveTabId(c); });
    assert.equal(activeTabStore.getActiveTabId(), c);
    assert.equal(activeTabStore.getPreviousActiveTabId(), rootView);

    // Repeated Cmd/Ctrl+W closes C -> B -> A predictably before falling back.
    await act(async () => { getState().closeSession(c); });
    assert.equal(activeTabStore.getActiveTabId(), b);

    await act(async () => { getState().closeSession(b); });
    assert.equal(activeTabStore.getActiveTabId(), a);

    await act(async () => { getState().closeSession(a); });
    assert.equal(activeTabStore.getActiveTabId(), rootView);
  });
}

test('useSessionState closing a workspace tab moves to adjacent terminal tab instead of jumping to vault/sftp', async (t) => {
  const getState = await mountSessionState(t);

  let a = '';
  let c = '';
  await act(async () => { a = getState().createLocalTerminal(); });
  await act(async () => {
    getState().createWorkspaceWithHosts('WS', [createLocalShellHost({ id: 'ws-local-1' })]);
  });
  const wsId = getState().workspaces[0].id;
  await act(async () => { c = getState().createLocalTerminal(); });

  // Place workspace visually between A and C: [a, wsId, c].
  await act(async () => { getState().reorderTabs(wsId, a, 'after'); });
  assert.deepEqual(getState().orderedTabs, [a, wsId, c]);

  // Visit SFTP, return to C, then close C -> WS -> A.
  await act(async () => { getState().setActiveTabId('sftp'); });
  await act(async () => { getState().setActiveTabId(c); });

  await act(async () => { getState().closeSession(c); });
  assert.equal(activeTabStore.getActiveTabId(), wsId);

  await act(async () => { getState().closeWorkspace(wsId); });
  assert.equal(activeTabStore.getActiveTabId(), a);

  await act(async () => { getState().closeSession(a); });
  assert.equal(activeTabStore.getActiveTabId(), 'sftp');
});
