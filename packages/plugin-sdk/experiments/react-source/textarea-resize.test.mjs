import { gcTest } from './gc-test.mjs';
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { useState } from 'react';
import { bindEnvironment, jsx, registerHostReactView } from './runtime.mjs';
import { compileRules } from './style.mjs';
import { probe } from './virtual-probe.mjs';

function fixture(t, attrs = {}, css = '', theme = 'light') {
  let listener, root;
  const latest = new Map();
  const views = {
    onDidReceiveMessage(_, fn) {
      listener = fn;
      return {
        dispose() {
          listener = null;
        },
      };
    },
    postMessage(_, message) {
      for (const op of message.ops) {
        if (op.op === 'insert') root ??= op.node;
        if (op.op === 'replaceProps') latest.set(op.nodeId, op.props);
      }
    },
  };
  bindEnvironment(views, { theme });
  const view = registerHostReactView(
    views,
    'caption',
    () => {
      const [value, change] = useState('初稿');
      return jsx('textarea', {
        rows: 3,
        value,
        onChange: (e) => change(e.currentTarget.value),
        ...attrs,
      });
    },
    compileRules(
      'textarea {resize:vertical; padding:7px 9px; border:1px solid black; width:100%; ' + css + '}',
      'form.css',
    ),
  );
  const instanceId = 'sheet';
  listener({ kind: 'host-ui.open', instanceId });
  t.after(() => view.dispose());
  const props = (node) => latest.get(node.id) ?? node.props;
  let eventId = 0;
  function emit(type, y, extra = {}) {
    const target = root.children[type === 'input' ? 0 : 1];
    assert.ok(target.events.includes(type === 'input' ? 'change' : type));
    listener({
      kind: 'host-ui.event',
      instanceId,
      event: {
        nodeId: target.id,
        type,
        pointerId: 1,
        button: 0,
        y,
        parentHeight: props(root).layout.height,
        eventId: ++eventId,
        ...extra,
      },
    });
  }
  return { root, emit, props, box: () => props(root).layout, field: () => props(root.children[0]) };
}

test('vertical grip resizes only its mounted field and keeps the native text and focus target intact', (t) => {
  const { root, emit, box, field } = fixture(t, { autoFocus: true }, 'height:58px; margin:4px;');
  assert.equal(box().height, 58);
  assert.equal(box().mt, 4);
  assert.equal(box().tabIndex, undefined);
  assert.equal(field().layout.mt, undefined);
  assert.equal(field().layout.autoFocus, true);
  assert.equal(root.children[1].props.layout.tabIndex, undefined);
  emit('pointerdown', 50);
  emit('pointermove', 130, { pointerId: 2 });
  assert.equal(box().height, 58);
  emit('pointermove', 130);
  emit('input', 0, { value: '新稿' });
  emit('pointermove', 130, { x: 2000 });
  assert.equal(box().height, 138);
  emit('pointermove', 94);
  assert.equal(box().height, 102);
  emit('pointercancel', 94);
  emit('pointermove', 75);
  assert.equal(box().height, 102);
  emit('pointerdown', 75);
  emit('pointermove', -105);
  emit('pointerup', -105);
  assert.equal(box().height, 16);
  emit('pointerdown', 20);
  emit('pointermove', 60);
  emit('pointerup', 60);
  assert.equal(box().height, 56);
  assert.equal(box().width, '100%');
  assert.equal(field().value, '新稿');
});

test('read-only resize respects both CSS bounds, disabled fields expose no grip', (t) => {
  const { emit, box } = fixture(t, { readOnly: true }, 'height:90px; min-height:72px; max-height:150px;');
  emit('pointerdown', 5);
  emit('pointermove', 400);
  assert.equal(box().height, 150);
  emit('pointermove', -500);
  assert.equal(box().height, 72);
  assert.equal(fixture(t, { disabled: true }).root.children.length, 1);
  assert.equal(fixture(t, {}, 'resize:none').root.kind, 'Textarea');
});

test('two bevelled diagonals stay within one drag target in each theme', (t) => {
  for (const theme of ['light', 'dark']) {
    const grip = fixture(t, {}, '', theme).root.children[1];
    const layers = grip.children.map((node) => node.props.layout.polygon);
    assert.equal(layers.length, 4);
    assert.equal(grip.props.layout.cursor, 'row-resize');
    const first = theme === 'dark' ? 0x00000099 : 0xffffff99;
    assert.equal(layers[0].colorRgba, first);
    assert.equal(layers[2].colorRgba, first);
    assert.equal(layers[2].points[0] - layers[0].points[0], 3.5);
    for (const { points } of layers) assert.ok(points.every((n) => n >= 0 && n <= 12));
  }
});

test('the drag mark shrinks only when the text exceeds the padded content box', (t) => {
  const { root, emit, field, props } = fixture(t, {}, 'font-size:12px; height:30px;');
  const mark = root.children[1];
  const gap = () =>
    props(mark.children[2]).layout.polygon.points[0] - props(mark.children[0]).layout.polygon.points[0];
  assert.equal(gap(), 3.5);
  assert.equal(field().layout.height, '100%');
  emit('pointerdown', 25);
  emit('pointermove', 24);
  assert.equal(gap(), 2.5);
  emit('pointermove', 25);
  emit('pointerup', 25);
  assert.equal(gap(), 3.5);
  assert.equal(field().value, '初稿');
  emit('input', 0, { value: 'part one\r\npart two' });
  assert.equal(gap(), 2.5);
  emit('pointerdown', 25);
  emit('pointermove', 39);
  emit('pointerup', 39);
  assert.equal(gap(), 3.5);
});

gcTest(import.meta.filename, 'closing a textarea mid-drag releases its change handler', async () => {
  const refs = [];
  function drag() {
    const onChange = () => assert.fail('a resize must not edit the text');
    refs.push(new WeakRef(onChange));
    const p = probe(
      () => jsx('textarea', { value: 'Diary', style: { resize: 'vertical' }, onChange }),
      'Stack',
    );
    try {
      const nodeId = p.area.children[1].id;
      p.send('pointerdown', { nodeId, pointerId: 1, button: 0, parentHeight: 40, y: 35 });
      p.send('pointermove', { nodeId, pointerId: 1, y: 95 });
      assert.equal(p.area.props.layout.height, 100);
    } finally {
      p.close();
    }
  }
  for (let i = 0; i < 100; ++i) drag();
  for (let i = 0; i < 3; ++i) {
    await new Promise((resolve) => setImmediate(resolve));
    globalThis.gc();
  }
  assert.equal(refs.filter((ref) => ref.deref()).length, 0);
});

test('resize diagnostics distinguish supported fields from other boxes and unsupported directions', () => {
  const issues = [];
  compileRules(
    'textarea{resize:vertical} textarea{resize:none} textarea{resize:both} textarea,aside{resize:vertical}',
    'a.css',
    issues,
  );
  assert.deepEqual(
    issues.map((i) => i.feature),
    ['resize', 'resize'],
  );
});
