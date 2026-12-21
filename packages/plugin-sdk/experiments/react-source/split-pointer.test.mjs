import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { test } from 'node:test';
import { useMemo } from 'react';
import { jsx, PluginSplitPane, registerHostReactView } from './runtime.mjs';
import { currentView } from './view-events.mjs';

function setup(t, props = {}) {
  let receive,
    tree,
    eventId = 0;
  const ended = [],
    outside = [],
    callbacks = [],
    patches = new Map();
  const record = (e) => outside.push(e.type);
  const view = registerHostReactView(
    {
      onDidReceiveMessage(_, listener) {
        receive = listener;
        return {
          dispose() {
            receive = null;
          },
        };
      },
      postMessage(_, message) {
        for (const op of message.ops) {
          if (op.op === 'insert') tree ??= op.node;
          if (op.op === 'replaceProps') patches.set(op.nodeId, op.props);
        }
      },
    },
    'split-events',
    function App() {
      const onResizeEnd = useMemo(() => {
        const callback = (detail) => ended.push(detail);
        callbacks.push(new WeakRef(callback));
        return callback;
      }, []);
      return jsx('main', {
        onPointerDown: record,
        onPointerMove: record,
        onPointerUp: record,
        onPointerCancel: record,
        onDoubleClick: record,
        onClick: record,
        children: jsx(PluginSplitPane, {
          ...props,
          onResizeEnd,
          children: [
            jsx('button', {
              onClick() {
                for (const type of ['pointermove', 'pointerup', 'pointercancel'])
                  currentView().add(type, record);
              },
              children: 'Listen',
            }),
            jsx('button', { children: 'Other' }),
          ],
        }),
      });
    },
  );
  t.after(() => view.dispose());
  const instanceId = 'panel';
  return {
    open() {
      receive({ kind: 'host-ui.open', instanceId });
      const [first, handle, second] = tree.children[0].children;
      const layout = (node) => (patches.get(node.id) ?? node.props).layout;
      function fire(type, coordinate = 0, node = handle) {
        assert.ok(node.events.includes(type), type);
        receive({
          kind: 'host-ui.event',
          instanceId,
          event: {
            type,
            nodeId: node.id,
            eventId: ++eventId,
            pointerId: 1,
            button: type === 'pointermove' ? -1 : 0,
            buttons: ['pointerdown', 'pointermove'].includes(type) ? 1 : 0,
            x: props.direction === 'vertical' ? 0 : coordinate,
            y: props.direction === 'vertical' ? coordinate : 0,
            parentWidth: 500,
            parentHeight: 400,
          },
        });
      }
      return { first, handle, second, layout, fire };
    },
    close() {
      receive({ kind: 'host-ui.close', instanceId });
      tree = undefined;
      patches.clear();
    },
    callbacks,
    ended,
    outside,
  };
}

test('drag target keeps hover feedback without idle movement, focus or keyboard interception', (t) => {
  const { open, ended } = setup(t, { direction: 'vertical', initialSize: 180, minSize: 100, maxSize: 420 });
  const { first, handle, second, layout, fire } = open();
  const stripe = handle.children[0];
  assert.equal(layout(handle).cursor, 'row-resize');
  assert.equal(layout(handle).dragOnly, true);
  assert.equal(layout(handle).tabIndex, undefined);
  assert(!handle.events.includes('keydown'));
  assert.equal(layout(first.children[0]).tabIndex, 0);
  assert.equal(layout(second.children[0]).tabIndex, 0);
  assert.equal(layout(stripe).height, 1);
  fire('mouseenter');
  assert.equal(layout(stripe).height, 2);
  fire('pointerdown', 180);
  fire('mouseleave');
  fire('pointermove', 480);
  assert.equal(layout(stripe).height, 2);
  assert.equal(layout(first).height, 336);
  fire('pointercancel', 480);
  assert.equal(layout(stripe).height, 1);
  fire('dblclick');
  assert.equal(layout(first).height, 336);
  assert.deepEqual(ended, [{ size: 336, collapsed: false }]);
});

test('divider events stay inside the widget, pane content can still reach outer handlers', (t) => {
  const { open, ended, outside } = setup(t, {
    collapsible: true,
    initialSize: 268,
    minSize: 200,
    maxSize: 460,
  });
  const { first, layout, fire } = open();
  fire('click', 0, first.children[0]);
  assert.deepEqual(outside.splice(0), ['click']);
  fire('pointerdown', 268);
  fire('pointermove', 320);
  fire('pointerup', 320);
  fire('click', 320);
  fire('dblclick', 320);
  assert.equal(layout(first).width, 0);
  fire('dblclick', 0);
  assert.equal(layout(first).width, 320);
  fire('pointerdown', 320);
  fire('pointercancel', 320);
  assert.deepEqual(outside, []);
  assert.deepEqual(ended, [
    { size: 320, collapsed: false },
    { size: 0, collapsed: true },
    { size: 320, collapsed: false },
    { size: 320, collapsed: false },
  ]);
});

test('closed split views release resize callbacks even halfway through a drag', async (t) => {
  if (!global.gc) {
    assert(!process.execArgv.includes('--expose-gc'));
    execFileSync(
      process.execPath,
      ['--expose-gc', '--test-name-pattern=^closed split views', import.meta.filename],
      { env: { ...process.env, NODE_TEST_CONTEXT: undefined }, timeout: 15000, stdio: 'inherit' },
    );
    return;
  }
  const { open, close, callbacks, ended } = setup(t, {
    initialSize: 224,
    minSize: 180,
    maxSize: 340,
    collapsible: true,
  });
  for (let i = 0; i < 100; i++) {
    const { fire, first, layout } = open();
    assert.equal(layout(first).width, 224);
    fire('pointerdown', 224);
    fire('pointermove', 320);
    assert.equal(layout(first).width, 320);
    if (i % 2) fire('pointercancel', 320);
    close();
  }
  assert.equal(ended.length, 50);
  assert.equal(callbacks.length, 100);
  // Let the final cancelled drag and React's scheduled cleanup leave the
  // current job before sampling. Reading a WeakRef itself pins it for a job.
  for (let turn = 0; turn < 4; turn++) {
    await new Promise((resolve) => setImmediate(resolve));
    global.gc();
  }
  assert.equal(callbacks.filter((ref) => ref.deref()).length, 0);
});
