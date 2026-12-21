import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createElement as h } from 'react';
import { checkReleased, gcTest } from './gc-test.mjs';
import { probe } from './virtual-probe.mjs';
import { PluginDataGrid } from './runtime.mjs';

function mount() {
  const orders = [];
  const columns = [
    { name: 'one', width: 200 },
    { name: 'two', sortable: false, width: 100 },
  ];
  const rows = [[1, 2]];
  const onSortChange = (detail) => orders.push(detail);
  const p = probe(() => h(PluginDataGrid, { columns, rows, onSortChange }), 'Stack');
  const nodes = () => [...p.nodes.values()];
  const area = nodes().find((n) => n.kind === 'ScrollArea');
  p.send('measure', {
    nodeId: area.id,
    measurements: [{ nodeId: area.id, width: 840, height: 240, top: 0, left: 0 }],
  });
  const handles = nodes().filter((n) => n.props?.layout?.cursor === 'col-resize');
  assert.equal(handles.length, 2);
  const widths = () =>
    nodes()
      .filter((n) => n.events?.includes('dblclick'))
      .map((n) => n.props.layout.width);
  const send = (type, x, pointerId = 1, i = 0, button = 0) => {
    const grip = handles[i];
    assert(grip.events.includes(type), type);
    p.send(type, { nodeId: grip.id, x, pointerId, button });
  };
  return {
    handles,
    orders,
    send,
    widths,
    close: p.close,
    refs: [new WeakRef(columns), new WeakRef(rows), new WeakRef(onSortChange)],
  };
}

test('column grips highlight their own 6px strip on hover without motion or sorting', (t) => {
  const { handles, orders, send, widths, close } = mount();
  t.after(close);
  for (const [i, grip] of handles.entries()) {
    const layout = () => grip.props.layout;
    assert.equal(layout().width, 6);
    assert.equal(layout().dragOnly, true);
    assert.equal(layout().tabIndex, undefined);
    assert(!grip.events.includes('click'));
    assert(!grip.events.includes('dblclick'));
    assert.equal(layout().backgroundRgba, undefined);
    send('mouseenter', 0, 1, i);
    assert.equal(layout().backgroundRgba, 0x0088ffff);
    assert.equal(layout().opacity, 0.6);
    assert.equal(handles[1 - i].props.layout.backgroundRgba, undefined);
    send('mouseleave', 0, 1, i);
    assert.equal(layout().backgroundRgba, undefined);
  }
  assert.deepEqual(widths(), [200, 100]);
  assert.deepEqual(orders, []);
});

test('only the originating pointer resizes and releases a grip, including after a cancelled drag', (t) => {
  const { send, widths, orders, close } = mount();
  t.after(close);
  send('pointerdown', 100);
  send('pointermove', 160);
  assert.deepEqual(widths(), [260, 100]);
  send('pointerdown', 200, 2);
  send('pointermove', 260, 2);
  send('pointercancel', 260, 2);
  send('pointerup', 260, 2);
  send('pointermove', 180);
  assert.deepEqual(widths(), [280, 100]);
  send('pointercancel', 180);
  send('pointermove', 1000);
  assert.deepEqual(widths(), [280, 100]);
  send('pointerdown', 120, 2, 0, 2);
  send('pointermove', 400, 2);
  assert.deepEqual(widths(), [280, 100]);
  send('pointerdown', 120, 3);
  send('pointermove', 1000, 3);
  send('pointerup', 1000, 3);
  send('pointermove', 0, 3);
  assert.deepEqual(widths(), [640, 100]);
  send('pointerdown', 500, 4, 1);
  send('pointermove', 0, 4, 1);
  send('pointerup', 0, 4, 1);
  assert.deepEqual(widths(), [640, 68]);
  assert.deepEqual(orders, []);
});

gcTest(
  import.meta.filename,
  'unmounted column grips release caller arrays and callbacks during hover and drag',
  async () => {
    const refs = [];
    function cycle(i) {
      const p = mount();
      refs.push(...p.refs);
      p.send('mouseenter', 100);
      p.send('pointerdown', 100);
      p.send('pointermove', 120);
      if (i % 2) p.send('pointercancel', 120);
      p.close();
    }
    for (let i = 0; i < 100; i++) cycle(i);
    await checkReleased(refs);
  },
);
