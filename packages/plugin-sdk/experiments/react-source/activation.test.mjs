import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createElement, useEffect, useState } from './author-react.mjs';
import { registerHostReactView } from './runtime.mjs';

// Same contract as Electron hostReact.test.tsx. The plugin observes activation
// through its own listener, independent of React's view lifetime.
test('activation reaches the plugin without replacing the mounted React view', () => {
  const listeners = new Set();
  const messages = [];
  const id = 'com.example.workbench';
  const views = {
    onDidReceiveMessage(viewId, fn) {
      assert.equal(viewId, id);
      listeners.add(fn);
      return { dispose() { listeners.delete(fn); } };
    },
    postMessage(viewId, m) {
      assert.equal(viewId, id);
      messages.push(m);
    },
  };
  const received = [];
  const plugin = views.onDidReceiveMessage(id, (m) => {
    if (m.kind === 'host-ui.activate') received.push(m);
  });
  let mounts = 0;
  let closes = 0;
  function Page() {
    const [count, set] = useState(0);
    useEffect(() => {
      mounts++;
      return () => { closes++; };
    }, []);
    return createElement('button', { onClick: () => set((n) => n + 1) }, String(count));
  }
  const registration = registerHostReactView(views, id, Page);
  const send = (m) => { for (const fn of listeners) fn(m); };
  try {
    const instanceId = 'view-a';
    send({ kind: 'host-ui.open', instanceId });
    const nodeId = messages.at(-1).ops[0].node.id;
    const click = (eventId) => send({
      kind: 'host-ui.event', instanceId, event: { type: 'click', nodeId, eventId },
    });
    click(1);
    const activations = [
      { kind: 'host-ui.activate', instanceId },
      { kind: 'host-ui.activate', instanceId, params: null },
      { kind: 'host-ui.activate', instanceId, params: { note: '中文' } },
    ];
    for (const m of activations) send(m);
    assert.deepEqual(received, activations);
    assert.equal(mounts, 1);
    assert.equal(closes, 0);
    click(2);
    assert.ok(messages.at(-1).ops.some((o) => o.op === 'setText' && o.text === '2'));
    send({ kind: 'host-ui.close', instanceId });
    assert.equal(closes, 1);
  } finally {
    registration.dispose();
    plugin.dispose();
  }
  assert.equal(listeners.size, 0);
});
