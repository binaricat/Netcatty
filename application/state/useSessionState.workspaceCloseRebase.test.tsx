import assert from 'node:assert/strict';
import test from 'node:test';
import React, { useEffect } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { JSDOM } from 'jsdom';
import { activeTabStore } from './activeTabStore';
import { useSessionState } from './useSessionState';
import type { Host } from '../../domain/models';

const settle = (ms = 20) => new Promise<void>(resolve => setTimeout(resolve, ms));

test('workspace Close does not restore removed panes when a queued session update is rebased', async () => {
  const dom = new JSDOM('<div id="root"></div>', { url: 'http://localhost' });
  const previous = new Map<string, PropertyDescriptor | undefined>();
  for (const [key, value] of Object.entries({
    window: dom.window, document: dom.window.document,
    localStorage: dom.window.localStorage, CustomEvent: dom.window.CustomEvent,
    Event: dom.window.Event,
  })) {
    previous.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, value });
  }
  const root = createRoot(document.getElementById('root')!);
  let state!: ReturnType<typeof useSessionState>;
  let closingId = '';
  const mounts = new Map<string, number>();
  function Pane({ id }: { id: string }) {
    useEffect(() => { mounts.set(id, (mounts.get(id) ?? 0) + 1); }, [id]);
    return null;
  }
  function Probe() {
    state = useSessionState({ persistSessionRestore: false });
    return <>
      <button onClick={() => state.closeWorkspace(closingId)}>Close</button>
      {state.sessions.map(s => <Pane key={s.id} id={s.id} />)}
    </>;
  }
  async function connect(name: string, count: number) {
    const hosts = Array.from({ length: count }, (_, i) => ({
      id: `${name}-${i}`, label: `${name}-${i}`, hostname: 'host.test',
      username: 'alice', protocol: 'ssh',
    } as Host));
    flushSync(() => state.createWorkspaceWithHosts(name, hosts));
    await settle();
    const workspace = state.workspaces.at(-1)!;
    flushSync(() => {
      for (const s of state.sessions.filter(s => s.workspaceId === workspace.id)) {
        state.updateSessionStatus(s.id, 'connected');
      }
    });
    await settle();
    return workspace;
  }
  async function close(id: string, queueCwd = false) {
    closingId = id;
    // A cwd observation without pendingInitialCwd queues a no-op update at
    // default priority. The discrete Close runs first; React later rebases
    // that queue. Wrapping this preparation in act would hide the schedule.
    const session = state.sessions.find(s => s.workspaceId === id)!;
    if (queueCwd) state.updateSessionRestoreCwd(session.id, '/home/alice');
    document.querySelector('button')!.click();
    await settle(100);
    assert(!state.workspaces.some(w => w.id === id));
    assert(!state.sessions.some(s => s.workspaceId === id), 'closed workspace sessions must stay removed after queued updates settle');
  }
  try {
    activeTabStore.setActiveTabId('vault', { recordPrevious: false });
    flushSync(() => root.render(<Probe />));
    const left = await connect('left', 2);
    const target = await connect('target', 6);
    const targetIds = state.sessions.filter(s => s.workspaceId === target.id).map(s => s.id);
    // Keep the target mounted while other connected workspaces are used.
    for (let i = 0; i < 3; i++) await close((await connect(`warm-${i}`, 2)).id);
    const right = await connect('right', 2);
    await close(right.id);
    await close(left.id);
    assert.deepEqual(state.sessions.map(s => s.id), targetIds);
    assert(state.sessions.every(s => s.status === 'connected'));
    assert.equal(activeTabStore.getActiveTabId(), target.id);
    await close(target.id, true);
    assert.equal(state.sessions.length, 0);
    assert.equal(state.workspaces.length, 0);
    assert.equal(activeTabStore.getActiveTabId(), 'vault');
    assert([...mounts.values()].every(count => count === 1), 'Close must not remount any closed pane');
  } finally {
    flushSync(() => root.unmount());
    activeTabStore.setActiveTabId('vault', { recordPrevious: false });
    await settle();
    dom.window.close();
    for (const [key, descriptor] of previous) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    }
  }
});
