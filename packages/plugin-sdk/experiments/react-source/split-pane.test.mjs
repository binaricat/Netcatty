import assert from 'node:assert/strict';
import { test } from 'node:test';
import { registerHostReactView, PluginSplitPane, jsx } from './runtime.mjs';

function fixture(props) {
  let receive, tree;
  const sizes = [];
  const results = new Map();
  const view = registerHostReactView(
    {
      onDidReceiveMessage(_, fn) {
        receive = fn;
        return {
          dispose() {
            receive = null;
          },
        };
      },
      postMessage(_, message) {
        for (const op of message.ops) {
          if (op.op === 'insert') tree ??= op.node;
          if (op.op === 'replaceProps') results.set(op.nodeId, op.props);
        }
      },
    },
    'split',
    () =>
      jsx(PluginSplitPane, {
        initialSize: 190,
        minSize: 100,
        maxSize: 430,
        ...props,
        onResizeEnd: (data) => sizes.push(data),
        children: [jsx('button', { children: 'Control' }), jsx('div', { children: 'Body' })],
      }),
  );
  const instanceId = 'root';
  receive({ kind: 'host-ui.open', instanceId });
  const [pane, handle] = tree.children;
  const propsOf = (item) => results.get(item.id) ?? item.props;
  const node = (item) => propsOf(item).layout;
  let eventId = 0;
  function emit(type, x, y, pointerId = 1) {
    assert(handle.events.includes(type));
    receive({
      kind: 'host-ui.event',
      instanceId,
      event: {
        type,
        pointerId,
        nodeId: handle.id,
        x,
        y,
        parentWidth: 380,
        parentHeight: 620,
        eventId: ++eventId,
      },
    });
  }
  return { emit, sizes, view, initial: tree, pane: () => node(pane), field: () => propsOf(pane.children[0]) };
}

test('split measures its own containing block, clamps, ignores unrelated pointers and reports once', () => {
  const { emit, sizes, view, pane, initial } = fixture({});
  try {
    assert.equal(initial.children[1].props.layout.cursor, 'col-resize');
    emit('pointerdown', 290, 0);
    emit('pointermove', 400, 0, 2);
    assert.equal(pane().width, 190);
    emit('pointermove', 490, 0);
    assert.equal(pane().width, 316);
    emit('pointerup', 490, 0);
    emit('pointercancel', 490, 0);
    emit('dblclick', 490, 0);
    assert.deepEqual(sizes, [{ size: 316, collapsed: false }]);
    emit('pointerdown', 490, 0);
    emit('pointermove', 0, 0);
    emit('pointercancel', 0, 0);
    assert.equal(pane().width, 100);
    assert.deepEqual(sizes[1], { size: 100, collapsed: false });
  } finally {
    view.dispose();
  }
});

test('vertical split keeps the last width of an open pane and skips controls on collapse', () => {
  const { emit, sizes, view, pane, field } = fixture({ direction: 'vertical', collapsible: true });
  try {
    emit('pointerdown', 0, 190);
    emit('pointermove', 440, 235);
    assert.equal(pane().height, 235);
    emit('pointermove', 440, 40);
    emit('pointerup', 440, 40);
    assert.equal(pane().height, 0);
    assert.equal(field().layout.tabIndex, undefined);
    assert.equal(field().disabled, true);
    emit('dblclick', 440, 40);
    assert.equal(pane().height, 235);
    assert.equal(field().layout.tabIndex, 0);
    assert.ok(!field().disabled);
    assert.deepEqual(sizes, [
      { size: 0, collapsed: true },
      { size: 235, collapsed: false },
    ]);
  } finally {
    view.dispose();
  }
});
