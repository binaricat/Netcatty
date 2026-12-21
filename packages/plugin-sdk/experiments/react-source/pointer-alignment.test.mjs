import assert from 'node:assert/strict';
import { test } from 'node:test';
import { resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { useState } from './author-react.mjs';
import { jsx, registerHostReactView } from './runtime.mjs';
import { compileRules } from './style.mjs';
import { currentView } from './view-events.mjs';

function mount(t, css, render) {
  let receive;
  let sequence = 0;
  const changes = [];
  const views = {
    onDidReceiveMessage(_, listener) {
      receive = listener;
      return {
        dispose() {
          receive = null;
        },
      };
    },
    postMessage(_, message) {
      changes.push(...message.ops);
    },
  };
  const handle = registerHostReactView(views, 'pointer', render, compileRules(css, 'style.css'));
  t.after(() => handle.dispose());
  const instanceId = 'example';
  receive({ kind: 'host-ui.open', instanceId });
  return {
    root: changes[0].node,
    close() {
      receive({ kind: 'host-ui.close', instanceId });
    },
    fire(node, type, extra = {}) {
      changes.length = 0;
      const event = { nodeId: node.id, eventId: ++sequence, type, ...extra };
      receive({ kind: 'host-ui.event', instanceId, event });
      return changes;
    },
  };
}

test('pointer-enabled islands restore ancestor hover and press only inside the island', (t) => {
  const { root, fire } = mount(
    t,
    `
    aside { pointer-events:none; opacity:0.9 }
    aside:hover { opacity:0.6 }
    aside:active { opacity:0.2 }
    .live { pointer-events:auto }
  `,
    () =>
      jsx('aside', {
        children: jsx('section', {
          children: [
            jsx('span', { children: 'Decoration' }, 'decoration'),
            jsx('span', { className: 'live', children: 'Pin' }, 'pin'),
          ],
        }),
      }),
  );
  const [group] = root.children;
  const [decoration, pin] = group.children;
  for (const ignored of [root, group, decoration]) assert.deepEqual(ignored.events, []);
  assert.deepEqual(pin.events.slice().sort(), [
    'mouseenter',
    'mouseleave',
    'pointercancel',
    'pointerdown',
    'pointerup',
  ]);
  for (const [type, opacity] of [
    ['mouseenter', 0.6],
    ['pointerdown', 0.2],
    ['pointercancel', 0.6],
    ['mouseleave', 0.9],
  ]) {
    assert.equal(fire(pin, type).find((op) => op.nodeId === root.id)?.props.layout.opacity, opacity, type);
  }
});

test('passthrough layers still receive nested capture and bubble without subscribing decoration', (t) => {
  const seen = [];
  const record = (e) => seen.push([e.type, e.target.id, e.currentTarget.id]);
  const { root, fire } = mount(
    t,
    `
    aside {pointer-events:none}
    .live {pointer-events:auto}
  `,
    () =>
      jsx('aside', {
        id: 'main',
        onPointerDownCapture: record,
        onPointerMove: record,
        onPointerUp: record,
        onWheel: record,
        onContextMenu: record,
        onDoubleClick: record,
        children: jsx('div', {
          id: 'group',
          onPointerDown: record,
          children: jsx('span', { id: 'icon', className: 'live', children: 'Open' }),
        }),
      }),
  );
  const [group] = root.children;
  const [icon] = group.children;
  for (const ignored of [root, group]) assert.deepEqual(ignored.events, []);
  const types = ['pointerdown', 'pointermove', 'pointerup', 'wheel', 'contextmenu', 'dblclick'];
  assert.deepEqual(icon.events.slice().sort(), types.slice().sort());
  for (const type of types) fire(icon, type);
  assert.deepEqual(seen, [
    ['pointerdown', 'icon', 'main'],
    ['pointerdown', 'icon', 'group'],
    ...types.slice(1).map((type) => [type, 'icon', 'main']),
  ]);
});

test('a drag region supports view-local movement and cancellation without per-element handlers', (t) => {
  const seen = [];
  let scope;
  function start() {
    scope = currentView();
    for (const type of ['pointermove', 'pointerup', 'pointercancel']) scope.add(type, drag);
  }
  function drag(event) {
    seen.push(event.type);
    if (event.type !== 'pointermove')
      for (const type of ['pointermove', 'pointerup', 'pointercancel']) scope.remove(type, drag);
  }
  const { root, fire, close } = mount(t, '.drag {touch-action:none}', () =>
    jsx('div', {
      children: [
        jsx('div', { onPointerDown: start, className: 'drag' }, 'drag'),
        jsx('div', { onPointerDown: start }, 'plain'),
        jsx('div', { className: 'drag' }, 'static'),
      ],
    }),
  );
  const [dragArea, plain, passive] = root.children;
  assert.equal(dragArea.props.layout.dragOnly, true);
  assert.equal(plain.props.layout.dragOnly, undefined);
  assert.equal(passive.props.layout.dragOnly, undefined);
  assert.deepEqual(plain.events, ['pointerdown']);
  assert.deepEqual(passive.events, []);
  assert.deepEqual(dragArea.events.slice().sort(), [
    'pointercancel',
    'pointerdown',
    'pointermove',
    'pointerup',
  ]);
  for (let i = 0; i < 100; i++) {
    const end = i % 2 === 0 ? 'pointerup' : 'pointercancel';
    for (const type of ['pointerdown', 'pointermove', end, 'pointermove']) fire(dragArea, type);
    assert.deepEqual(seen.splice(0), ['pointermove', end]);
  }
  fire(dragArea, 'pointerdown');
  close();
  fire(dragArea, 'pointermove');
  scope.emit({ type: 'pointermove' });
  assert.deepEqual(seen, []);
});

test('drag-only routing preserves independent hover, native fields and unsupported touch diagnostics', (t) => {
  const diagnostics = [];
  compileRules(
    'section{touch-action:none} div{touch-action:auto} aside{touch-action:pan-x} span{touch-action:pinch-zoom}',
    'touch.css',
    diagnostics,
  );
  assert.deepEqual(
    diagnostics.map((d) => d.feature),
    ['touch-action', 'touch-action'],
  );
  const seen = [];
  const props = {
    onPointerDown() {},
    onPointerMove: (e) => seen.push(e.clientX),
    onMouseEnter: () => seen.push('enter'),
    onMouseLeave: () => seen.push('leave'),
  };
  const { root, fire } = mount(t, 'button, input { touch-action:none }', () =>
    jsx('div', { children: ['button', 'input', 'section'].map((tag) => jsx(tag, props, tag)) }),
  );
  const [button, input, chart] = root.children;
  assert.deepEqual(
    [button, input, chart].map((n) => n.props.layout.dragOnly),
    [true, undefined, undefined],
  );
  fire(button, 'mouseenter');
  fire(button, 'mouseleave');
  fire(chart, 'pointermove', { x: 44, buttons: 0 });
  assert.deepEqual(seen, ['enter', 'leave', 44]);
});

test('map pin retains capture across rerenders and releases on up, cancel, removal and view close', (t) => {
  let pin;
  const observed = [];
  const { root, fire, close } = mount(t, 'button{touch-action:none}', function MapEditor() {
    const [count, setCount] = useState(0);
    const [visible, setVisible] = useState(true);
    return jsx('div', {
      children: [
        visible &&
          jsx(
            'button',
            {
              onPointerDown(e) {
                pin = e.currentTarget;
                assert.equal(pin.hasPointerCapture(e.pointerId), false);
                assert.throws(() => pin.setPointerCapture(e.pointerId + 1), /matching active/);
                pin.setPointerCapture(e.pointerId);
                setCount((v) => v + 1);
              },
              onPointerMove(e) {
                observed.push(e.currentTarget.hasPointerCapture(e.pointerId));
              },
              children: String(count),
            },
            'pin',
          ),
        jsx('button', { onClick: () => setVisible((v) => !v), children: 'Toggle' }, 'toggle'),
      ],
    });
  });
  const [item, toggle] = root.children;
  const press = { pointerId: 1, button: 0, buttons: 1 };
  for (let i = 0; i < 100; i++) {
    fire(item, 'pointerdown', press);
    assert.equal(pin.hasPointerCapture(1), true);
    assert.equal(pin.hasPointerCapture(2), false);
    fire(item, 'pointermove', { ...press, x: -48, y: 810 });
    assert.equal(observed.pop(), true);
    fire(item, 'pointerup', { pointerId: 2 });
    assert.equal(pin.hasPointerCapture(1), true);
    fire(item, i % 2 ? 'pointerup' : 'pointercancel', { pointerId: 1 });
    assert.equal(pin.hasPointerCapture(1), false);
    assert.throws(() => pin.setPointerCapture(1), /matching active/);
  }
  fire(item, 'pointerdown', press);
  const removed = pin;
  fire(toggle, 'click');
  assert.equal(removed.hasPointerCapture(1), false);
  const replacement = fire(toggle, 'click').find((op) => op.op === 'insert').node;
  fire(replacement, 'pointerdown', press);
  assert.equal(pin.hasPointerCapture(1), true);
  assert.equal(removed.hasPointerCapture(1), false);
  close();
  assert.equal(pin.hasPointerCapture(1), false);
});

test('V1 canvas labels and notifications never intercept graph actions', (t) => {
  const repo = resolve(import.meta.dirname, '../../../../../netcatty-database-plugin');
  const sheet = spawnSync(
    'git',
    ['-C', repo, 'show', 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad:src/style.css'],
    { encoding: 'utf8' },
  );
  if (sheet.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
  const events = [];
  const onPointerDown = (e) => {
    e.stopPropagation();
    e.currentTarget.setPointerCapture(e.pointerId);
    assert.equal(e.currentTarget.hasPointerCapture(e.pointerId), true);
    events.push(e.currentTarget.id);
  };
  const display = (className, children) =>
    jsx('div', { className, title: 'Decoration', children }, className);
  const { root, fire } = mount(t, sheet.stdout, () =>
    jsx('main', {
      className: 'ndb-workbench',
      children: [
        display('ndb-sidebar-search', jsx('img', { className: 'host-icon', src: 'asset:prev.svg' })),
        display('ndb-toast-stack', display('ndb-toast', jsx('span', { children: 'Changed' }))),
        jsx(
          'div',
          {
            id: 'stage',
            className: 'ndb-graph-canvas-stage',
            onPointerDown,
            onPointerMove: (e) => events.push(e.type),
            onPointerCancel: (e) => events.push(e.type),
            children: [
              display('ndb-graph-truncation', 'More'),
              display('ndb-graph-edges-layer', display('ndb-graph-edge-label', 'Related')),
              display(
                'ndb-graph-nodes-layer',
                jsx('button', {
                  id: 'dot',
                  className: 'ndb-graph-node',
                  onPointerDown,
                  children: jsx('span', { className: 'ndb-graph-node-title', children: 'Name' }),
                }),
              ),
            ],
          },
          'graph',
        ),
      ],
    }),
  );
  const [search, toast, stage] = root.children;
  const [label, edges, nodes] = stage.children;
  const dot = nodes.children[0];
  function passive(node) {
    assert.deepEqual(
      (node.events ?? []).filter((name) => /mouse|wheel|pointer|click/.test(name)),
      [],
    );
    assert.equal(node.props?.layout?.occlude, undefined);
    assert.equal(node.props?.layout?.cursor, undefined);
    assert.equal(node.props?.layout?.tooltip, undefined);
    for (const child of node.children ?? []) passive(child);
  }
  for (const item of [search.children[0], toast, label, edges, dot.children[0]]) passive(item);
  for (const item of [dot, stage]) {
    assert.equal(item.props.layout.dragOnly, true);
    for (const type of ['pointerdown', 'pointermove', 'pointercancel'])
      fire(item, type, { pointerId: 1, button: 0, buttons: type === 'pointercancel' ? 0 : 1 });
  }
  assert.deepEqual(events, ['dot', 'pointermove', 'pointercancel', 'stage', 'pointermove', 'pointercancel']);
});

test('a style-only pressed state never swallows the drag of an outer gesture handler', (t) => {
  const seen = [];
  const track = (e) => seen.push([e.type, e.currentTarget.id, e.target.id]);
  const { root, fire } = mount(
    t,
    `
    aside {pointer-events:none}
    aside:active {opacity:0.3}
    span {pointer-events:auto}
  `,
    () =>
      jsx('main', {
        id: 'stage',
        onPointerDown: track,
        onPointerMove: track,
        onPointerUp: track,
        children: jsx('aside', { children: jsx('span', { children: 'Move', id: 'pin' }) }),
      }),
  );
  const pin = root.children[0].children[0];
  const types = ['pointerdown', 'pointermove', 'pointerup'];
  for (const type of types) fire(pin, type);
  assert.deepEqual(
    seen,
    types.map((type) => [type, 'stage', 'pin']),
  );
});

test('explicit drag handlers support capture without touch-action, keeping hover and both release paths', (t) => {
  let active;
  const events = [];
  const start = (e) => {
    e.stopPropagation();
    active = e.currentTarget;
    active.setPointerCapture(e.pointerId);
  };
  const record = (e) => events.push([e.type, e.target.id, e.target.hasPointerCapture(e.pointerId)]);
  const { root, fire, close } = mount(t, '', () =>
    jsx('section', {
      id: 'timeline',
      onPointerDown: start,
      onPointerMove: record,
      onPointerUp: record,
      onPointerCancel: record,
      children: jsx('button', { id: 'marker', onPointerDown: start, children: 'Marker' }),
    }),
  );
  const [marker] = root.children;
  const press = { pointerId: 7, button: 0, buttons: 1 };
  for (const [node, name] of [
    [root, 'timeline'],
    [marker, 'marker'],
  ]) {
    assert.equal(node.props.layout?.dragOnly, undefined);
    for (const type of ['pointermove', 'pointerup', 'pointercancel', 'pointerdown'])
      assert(node.events.includes(type));
    fire(node, 'pointermove', { ...press, buttons: 0 });
    assert.deepEqual(events.pop(), ['pointermove', name, false]);
    for (let cycle = 0; cycle < 100; cycle++) {
      fire(node, 'pointerdown', press);
      assert(active.hasPointerCapture(7));
      assert.throws(() => active.setPointerCapture(8), /matching active/);
      fire(node, 'pointermove', press);
      assert.deepEqual(events.pop(), ['pointermove', name, true]);
      const end = cycle % 2 ? 'pointercancel' : 'pointerup';
      fire(node, end, { pointerId: 7 });
      assert.deepEqual(events.pop(), [end, name, true]);
      assert.equal(active.hasPointerCapture(7), false);
    }
  }
  fire(marker, 'pointerdown', press);
  close();
  assert.equal(active.hasPointerCapture(7), false);
  assert.throws(() => active.setPointerCapture(7), /matching active/);
});

test('incomplete gesture subscriptions cannot claim a press or add a move stream', (t) => {
  let seen = false;
  const { root, fire } = mount(t, '', () =>
    jsx('button', {
      onPointerDown(e) {
        assert.equal(e.currentTarget.setPointerCapture, undefined);
        seen = true;
      },
      onPointerUp() {},
      children: 'Pulse',
    }),
  );
  assert(!root.events.includes('pointermove'));
  fire(root, 'pointerdown', { pointerId: 3, button: 0, buttons: 1 });
  assert.equal(seen, true);
});

test('a bubbling press can transfer capture to its parent without retaining the child or seizing siblings', (t) => {
  const log = [];
  const record = (e) => log.push([e.type, e.currentTarget.id, e.target.id]);
  let child, parent;
  const { root, fire, close } = mount(t, '', function Strip() {
    const [tick, update] = useState(0);
    return jsx('section', {
      id: 'track',
      onPointerDown(e) {
        record(e);
        parent = e.currentTarget;
        parent.setPointerCapture(e.pointerId);
        update((v) => v + 1);
      },
      onPointerMove: record,
      onPointerUp: record,
      onPointerCancel: record,
      children: [
        jsx(
          'button',
          {
            id: 'thumb',
            onPointerDown(e) {
              child = e.currentTarget;
              child.setPointerCapture(e.pointerId);
              if (tick % 2) e.stopPropagation();
            },
            onPointerMove: record,
            onPointerUp: record,
            onPointerCancel: record,
            children: String(tick),
          },
          'handle',
        ),
        jsx(
          'button',
          {
            id: 'other',
            onPointerDown(e) {
              e.stopPropagation();
            },
            onPointerMove: record,
            children: 'Sibling',
          },
          'other',
        ),
      ],
    });
  });
  const [thumb, other] = root.children;
  const press = { pointerId: 1, button: 0, buttons: 1 };
  fire(thumb, 'pointerdown', press);
  assert.deepEqual(log.splice(0), [['pointerdown', 'track', 'thumb']]);
  assert(parent.hasPointerCapture(1));
  assert.equal(child.hasPointerCapture(1), false);
  fire(thumb, 'pointermove', press);
  assert.deepEqual(log.splice(0), [['pointermove', 'track', 'track']]);
  fire(other, 'pointermove', press);
  assert.deepEqual(log.splice(0), [
    ['pointermove', 'other', 'other'],
    ['pointermove', 'track', 'other'],
  ]);
  fire(thumb, 'pointercancel', { pointerId: 1 });
  assert.deepEqual(log.splice(0), [['pointercancel', 'track', 'track']]);
  assert.equal(parent.hasPointerCapture(1), false);
  assert.throws(() => child.setPointerCapture(1), /matching active/);
  fire(thumb, 'pointerdown', press);
  assert.equal(parent.hasPointerCapture(1), false);
  assert(child.hasPointerCapture(1));
  fire(thumb, 'pointerup', { pointerId: 1 });
  assert.deepEqual(log.splice(0), [
    ['pointerup', 'thumb', 'thumb'],
    ['pointerup', 'track', 'thumb'],
  ]);
  assert.equal(child.hasPointerCapture(1), false);
  close();
});
