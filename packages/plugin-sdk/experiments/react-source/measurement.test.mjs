import { useEffect as useSourceEffect } from './author-react.mjs';
import { currentView } from './view-events.mjs';
import { execFileSync } from 'node:child_process';
import assert from 'node:assert/strict';
import test from 'node:test';
import { useEffect, useRef, useState } from 'react';
import { jsx, registerHostReactView } from './runtime.mjs';

function mount(component) {
  let listener;
  const updates = [];
  const registration = registerHostReactView(
    {
      onDidReceiveMessage(id, callback) {
        listener = callback;
        return {
          dispose() {
            listener = null;
          },
        };
      },
      postMessage(id, msg) {
        updates.push(msg);
      },
    },
    'test',
    component,
  );
  const send = (instanceId, kind, event) => listener({ instanceId, kind: 'host-ui.' + kind, event });
  function open(instance) {
    const offset = updates.length;
    send(instance, 'open');
    return updates[offset].ops[0].node;
  }
  return { open, send, updates, dispose: () => registration.dispose() };
}

test('measured refs stay local, use immutable values and detach on close', () => {
  const refs = [];
  const app = mount(function Panel() {
    const ref = useRef(null);
    useEffect(() => {
      refs.push(ref);
    }, []);
    return jsx('input', { disabled: true, ref });
  });
  try {
    const { id: nodeId, events } = app.open('a');
    assert.deepEqual(events, ['measure']);
    assert.equal(app.open('b').id, nodeId);
    const [a, b] = refs;
    const box = { nodeId, left: -5, top: 1.5, width: 240, height: 80 };
    const update = (eventId, measurements) =>
      app.send('a', 'event', { eventId, type: 'measure', nodeId: 'root', measurements });
    assert.equal(a.current.getBoundingClientRect().width, 0);
    update(1, [box]);
    assert.deepEqual(a.current.getBoundingClientRect(), {
      left: -5,
      x: -5,
      top: 1.5,
      y: 1.5,
      width: 240,
      height: 80,
      right: 235,
      bottom: 81.5,
    });
    const snapshot = a.current.getBoundingClientRect();
    // Reusing a host message after dispatch must not mutate live ref geometry.
    box.width = 0;
    assert.deepEqual(a.current.getBoundingClientRect(), snapshot);
    box.width = 240;
    update(2, [
      { ...box, width: -1 },
      { ...box, top: NaN },
      { ...box, nodeId: 'detached' },
    ]);
    update(3, Array(257).fill({ ...box, width: 1 }));
    assert.deepEqual(a.current.getBoundingClientRect(), snapshot);
    update(4, [{ ...box, width: 900 }]);
    assert.equal(a.current.getBoundingClientRect().width, 900);
    assert.equal(snapshot.width, 240);
    assert.equal(b.current.getBoundingClientRect().width, 0);
    app.send('a', 'close');
    assert.equal(a.current, null);
    update(5, [box]);
    assert.equal(b.current.getBoundingClientRect().width, 0);
  } finally {
    app.dispose();
  }
  assert.equal(refs[1].current, null);
});

test('wheel registration, cancellation and ref cleanup survive rerender and repeated mount', async () => {
  const calls = [];
  let cleaned = 0;
  const app = mount(function Panel() {
    const ref = useRef(null);
    const [show, setShow] = useState(true);
    useEffect(() => {
      const el = ref.current;
      const callback = (event) => {
        event.preventDefault();
        calls.push([event.clientX - el.getBoundingClientRect().left, event.deltaY, event.defaultPrevented]);
        setShow(false);
      };
      el.addEventListener('wheel', callback, { passive: false });
      el.addEventListener('wheel', callback);
      return () => {
        el.removeEventListener('wheel', callback);
        cleaned++;
      };
    }, []);
    return show ? jsx('div', { ref }) : null;
  });
  try {
    for (let i = 1; i <= 100; i++) {
      const { id: nodeId } = app.open('a');
      const deadline = Date.now()+1000;
      while (!app.updates.at(-1).ops.some((op) => op.events?.includes('wheel') || op.node?.events?.includes('wheel'))) {
        assert.ok(Date.now()<deadline, 'missing wheel subscription');
        await new Promise((resolve) => setImmediate(resolve));
      }
      app.send('a', 'event', {
        eventId: 1,
        nodeId: 'root',
        type: 'measure',
        measurements: [{ nodeId, left: 15, top: 2, width: 100, height: 80 }],
      });
      for (const eventId of [2, 3])
        app.send('a', 'event', { nodeId, eventId, type: 'wheel', x: 40, deltaY: -20 });
      assert.equal(calls.length, i);
      assert.deepEqual(calls.at(-1), [25, -20, true]);
      app.send('a', 'close');
      assert.equal(cleaned, i);
    }
  } finally {
    app.dispose();
  }
});

test('author effects see the first measured frame, isolated across views and cancelled on close', async () => {
  const sizes = [];
  let released = 0;
  const app = mount(function Panel() {
    const first = useRef(null);
    const second = useRef(null);
    useSourceEffect(() => {
      sizes.push([first.current.getBoundingClientRect().width, second.current.getBoundingClientRect().width]);
      return () => {
        released++;
      };
    }, []);
    return jsx('section', { ref: first, children: jsx('div', { ref: second }) });
  });
  try {
    const { id, children } = app.open('a');
    app.open('b');
    app.open('c');
    const measure = (instanceId, eventId, nodeId, width) =>
      app.send(instanceId, 'event', {
        type: 'measure',
        nodeId: 'root',
        eventId,
        measurements: [{ nodeId, left: 0, top: 0, width, height: 100 }],
      });
    measure('a', 1, id, 320);
    measure('b', 1, id, 540);
    app.send('c', 'close');
    assert.deepEqual(sizes, []);
    measure('a', 2, children[0].id, 275);
    await new Promise((resolve) => setImmediate(resolve));
    assert.deepEqual(sizes, [[320, 275]]);
    measure('a', 3, id, 780);
    measure('b', 2, children[0].id, 430);
    await new Promise((resolve) => setImmediate(resolve));
    assert.deepEqual(sizes, [
      [320, 275],
      [540, 430],
    ]);
  } finally {
    app.dispose();
  }
  assert.equal(released, 2);
});

test('an unpainted view cannot strand author effects or run them after close', async () => {
  const called = [];
  const app = mount(function Panel() {
    const ref = useRef(null);
    useSourceEffect(() => {
      called.push(ref.current.getBoundingClientRect().width);
      return () => {
        called.push('done');
      };
    }, []);
    return jsx('div', { ref });
  });
  try {
    app.open('away');
    app.open('closed');
    app.send('closed', 'close');
    assert.deepEqual(called, []);
    await new Promise((resolve) => setTimeout(resolve, 300));
    assert.deepEqual(called, [0]);
  } finally {
    app.dispose();
  }
  assert.deepEqual(called, [0, 'done']);
});

test('retaining detached elements and view scopes does not retain listeners, timers or layout', async () => {
  if (!global.gc) {
    execFileSync(
      process.execPath,
      ['--expose-gc', '--test-name-pattern=^retaining detached', import.meta.filename],
      { env: { ...process.env, NODE_TEST_CONTEXT: undefined }, timeout: 10000 },
    );
    return;
  }
  const history = [];
  const tryLateSubscription = (entry) => {
    const [el] = entry;
    const late = () => el.getBoundingClientRect();
    el.addEventListener('wheel', late);
    entry.push(new WeakRef(late));
  };
  const app = mount(function Panel() {
    const ref = useRef(null);
    useSourceEffect(() => {
      const el = ref.current;
      const listener = () => el.getBoundingClientRect();
      el.addEventListener('wheel', listener);
      const scope = currentView();
      const drag = () => el.getBoundingClientRect().width;
      const tick = () => el.getBoundingClientRect().height;
      scope.add('pointermove', drag);
      scope.schedule(true, tick, 100).unref();
      // Intentionally omit cleanup. Even a retained, disposed scope must not
      // pin author state through a pointer listener or timer.
      history.push([el, scope, new WeakRef(listener), new WeakRef(drag), new WeakRef(tick)]);
    }, []);
    return jsx('div', { ref });
  });
  for (let i = 0; i < 100; i++) {
    const { id: nodeId } = app.open('cycle');
    app.send('cycle', 'event', {
      type: 'measure',
      nodeId: 'root',
      eventId: 1,
      measurements: [{ nodeId, left: 0, top: 0, width: 300, height: 70 }],
    });
    assert.equal(history.at(-1)[0].getBoundingClientRect().width, 300);
    app.send('cycle', 'close');
    // Async work can resolve after unmount. A stale ref must not restart
    // subscriptions or retain this late callback while the ref is reachable.
    tryLateSubscription(history.at(-1));
  }
  app.dispose();
  for (let i = 0; i < 3; i++) {
    await new Promise((resolve) => setImmediate(resolve));
    global.gc();
  }
  assert.equal(history.length, 100);
  for (const [el, , ...callbacks] of history) {
    assert.equal(el.getBoundingClientRect().width, 0);
    for (const callback of callbacks) assert.equal(callback.deref(), undefined);
  }
});

test('authored data belongs to the current view, tracks edits and is cleared from detached refs', () => {
  const ref = { current: null };
  const seen = [];
  const app = mount(function Card() {
    const [open, setOpen] = useState(false);
    return jsx('button', {
      ref, 'data-panel-id': 'private-id', 'data-open': open, 'data-index': 0,
      'data-absent': null, 'data-plugin-widget': 'internal',
      onClick(e) {
        seen.push([e.target.dataset.open, e.currentTarget.dataset.panelId, ref.current.dataset.open]);
        setOpen(!open);
      },
      children: 'Toggle',
    });
  });
  try {
    const { id: nodeId } = app.open('page');
    const element = ref.current;
    assert.deepEqual({ ...element.dataset }, { panelId: 'private-id', open: 'false', index: '0' });
    assert.ok(Object.isFrozen(element.dataset));
    app.send('page', 'event', { type: 'click', nodeId, eventId: 1 });
    assert.equal(element.dataset.open, 'true');
    app.send('page', 'event', { type: 'click', nodeId, eventId: 2 });
    assert.deepEqual(seen, [['false', 'private-id', 'false'], ['true', 'private-id', 'true']]);
    assert.ok(!JSON.stringify(app.updates).includes('private-id'));
    app.send('page', 'close');
    assert.equal(ref.current, null);
    assert.equal(element.dataset.panelId, undefined);
  } finally {
    app.dispose();
  }
});

test('a timeline can use measured bounds without a global window or a browser style service', async () => {
  const bindings = await import('./window-bindings.mjs');
  assert.equal(bindings.window, undefined);
  assert.equal(bindings['window.getComputedStyle'], undefined);
  assert.equal(typeof window, 'undefined');
  let detached;
  const seen = [];
  const app = mount(function Timeline() {
    const ref = useRef(null);
    const inspect = (event) => {
      const pane = ref.current;
      if (!pane) return null;
      if (typeof window !== 'undefined' && typeof window.getComputedStyle === 'function') {
        if (window.getComputedStyle(pane).position === 'static') return null;
      }
      const plot = pane.getBoundingClientRect();
      const button = event.currentTarget.getBoundingClientRect();
      seen.push([plot.width, button.left - plot.left, button.bottom - plot.top]);
      detached = pane;
    };
    return jsx('section', {
      ref,
      children: jsx('button', { onClick: inspect, children: 'Add mark' }),
    });
  });
  try {
    const a = app.open('a');
    const b = app.open('b');
    for (const [instance, panel, left] of [['a', a, 40], ['b', b, 70]]) {
      app.send(instance, 'event', {
        nodeId: 'root', eventId: 1, type: 'measure',
        measurements: [{ nodeId: panel.id, left, width: 600 - left, top: 16, height: 130 }],
      });
    }
    for (const [instance, panel] of [['b', b], ['a', a]]) {
      app.send(instance, 'event', {
        nodeId: panel.children[0].id, eventId: 2, type: 'click',
        targetLeft: 98, targetTop: 25, clientWidth: 70, clientHeight: 30,
      });
      app.send(instance, 'close');
      assert.equal(detached.getBoundingClientRect().width, 0);
      assert.equal(detached.ownerDocument, undefined);
      assert.equal(detached.getComputedStyle, undefined);
    }
    assert.deepEqual(seen, [[530, 28, 39], [560, 58, 39]]);
  } finally {
    app.dispose();
  }
});
