import assert from 'node:assert/strict';
import { test } from 'node:test';
import { useState } from 'react';
import { jsx, registerHostReactView, PluginCodeEditor } from './runtime.mjs';
import { basicViews } from './boundary.mjs';
import { lineStartOffset, MINIMAP_WIDTH, minimapTargetLine, sampleMinimapLines } from './editor-input-minimap.mjs';

function findNode(root, predicate) {
  if (!root || typeof root !== 'object') return null;
  if (predicate(root)) return root;
  for (const child of root.children ?? []) {
    const found = findNode(child, predicate);
    if (found) return found;
  }
  return null;
}

function mount(t, initial, props = {}) {
  const updates = [];
  let listener;
  const views = basicViews({
    postMessage(_, msg) { updates.push(msg); },
    onDidReceiveMessage(_, cb) {
      listener = cb;
      return { dispose() { listener = null; } };
    },
  });
  const reg = registerHostReactView(views, 'minimap-test', () => {
    const [value, setValue] = useState(initial);
    return jsx(PluginCodeEditor, {
      value,
      height: 200,
      onChange(e) { setValue(e.value); },
      ...props,
    });
  });
  t.after(() => reg.dispose());
  const instanceId = 'doc';
  listener({ kind: 'host-ui.open', instanceId });
  const root = updates[0].ops[0].node;
  const textarea = root.children[0];
  let serial = 0;
  function send(nodeId, type, extra = {}) {
    updates.length = 0;
    listener({
      kind: 'host-ui.event',
      instanceId,
      event: { nodeId, type, eventId: ++serial, ...extra },
    });
    return updates.flatMap((u) => u.ops);
  }
  return { root, textarea, updates, send, close: () => listener({ kind: 'host-ui.close', instanceId }) };
}

test('sampleMinimapLines bounds rows on huge documents and tracks indentation and density', () => {
  const short = sampleMinimapLines('SELECT *\n  FROM users\n\n    WHERE id = 1;');
  assert.equal(short.totalLines, 4);
  assert.equal(short.rows, 4);
  assert.deepEqual([...short.indents], [0, 2, 0, 4]);
  assert.deepEqual([...short.lengths], [8, 10, 0, 13]);

  const huge = Array.from({ length: 2000 }, (_, i) => `  line_${i} = ${i};`).join('\n');
  const sampled = sampleMinimapLines(huge);
  assert.equal(sampled.totalLines, 2000);
  assert.equal(sampled.rows, 96);
  assert.ok(sampled.lengths.every((n) => n > 0));

  assert.equal(lineStartOffset('a\nbc\ndef', 1), 0);
  assert.equal(lineStartOffset('a\nbc\ndef', 2), 2);
  assert.equal(lineStartOffset('a\nbc\ndef', 3), 5);
  assert.equal(minimapTargetLine(4, 200, 100, 96), 1);
  assert.equal(minimapTargetLine(196, 200, 100, 96), 100);
});

test('minimap renders only basic primitives, updates viewport on scroll, and jumps caret on click and drag', (t) => {
  const off = mount(t, 'one\ntwo', { minimap: false, lineNumbers: 'off' });
  assert.equal(off.textarea.props.layout.pr, 9);
  assert.equal(off.root.children.length, 1);

  const text = Array.from({ length: 120 }, (_, i) => `${' '.repeat((i % 4) * 2)}SELECT ${i};`).join('\n');
  const on = mount(t, text, { minimap: true, lineNumbers: 'on' });
  assert.equal(on.textarea.kind, 'Textarea');
  assert.equal(on.textarea.props.layout.pr, 9 + MINIMAP_WIDTH);
  assert.ok(on.textarea.events.includes('scroll'));

  // Locate the DrawingSurface root (Stack with width=MINIMAP_WIDTH and onMeasure).
  const surface = findNode(on.root, (n) => n.kind === 'Stack' && n.props?.layout?.width === MINIMAP_WIDTH && n.events?.includes('measure'));
  assert.ok(surface, 'expected minimap DrawingSurface Stack');

  // Measure the minimap surface to emit base density + overlay viewport commands.
  const measureOps = on.send('root', 'measure', {
    measurements: [{ nodeId: surface.id, left: 400, top: 0, width: MINIMAP_WIDTH, height: 200 }],
  });
  const baseInsert = measureOps.find((op) => op.op === 'insert' && op.node?.props?.layout?.drawing?.length > 10);
  const overlayInsert = measureOps.find((op) => op.op === 'insert' && op.node?.props?.layout?.drawing?.length === 2);
  assert.ok(baseInsert, 'expected base line-density drawing commands');
  assert.ok(baseInsert.node.props.layout.drawing.length <= 96);
  assert.ok(overlayInsert, 'expected overlay viewport + active-line drawing commands');
  const initialOverlayY = overlayInsert.node.props.layout.drawing[0].points[1];

  // Scrolling the textarea moves only the overlay viewport indicator (base scene stays untouched).
  const scrollOps = on.send(on.textarea.id, 'scroll', { scrollLeft: 0, scrollTop: 1200 });
  const overlayUpdate = scrollOps.find((op) => op.op === 'replaceProps' && op.nodeId === overlayInsert.node.id);
  assert.ok(overlayUpdate, 'expected overlay update on scroll');
  assert.ok(overlayUpdate.props.layout.drawing[0].points[1] > initialOverlayY);
  assert.ok(!scrollOps.some((op) => op.nodeId === baseInsert.node.id), 'base line-density layer must stay memoized on scroll');

  // Clicking near the bottom of the minimap jumps the textarea caret to a deep line.
  const clickOps = on.send(surface.id, 'pointerdown', { clientX: 420, clientY: 160 });
  const jumpSel = clickOps.find((op) => op.nodeId === on.textarea.id && op.props?.selectionRequest)?.props;
  assert.ok(jumpSel, 'expected selection jump on minimap click');
  assert.equal(jumpSel.selectionStart, jumpSel.selectionEnd);
  assert.ok(jumpSel.selectionStart > text.length * 0.5, `expected jump past midpoint, got ${jumpSel.selectionStart}`);

  // Dragging upwards scrubs the caret back toward the top, and pointerup ends drag.
  const dragOps = on.send(surface.id, 'pointermove', { clientX: 420, clientY: 12 });
  const dragSel = dragOps.find((op) => op.nodeId === on.textarea.id && op.props?.selectionRequest)?.props;
  assert.ok(dragSel && dragSel.selectionStart < jumpSel.selectionStart);
  on.send(surface.id, 'pointerup', { clientX: 420, clientY: 12 });
  const afterUp = on.send(surface.id, 'pointermove', { clientX: 420, clientY: 180 });
  assert.ok(!afterUp.some((op) => op.nodeId === on.textarea.id && op.props?.selectionRequest));
});

test('mounting and closing 100 editors with minimap releases all callbacks and closures', async (t) => {
  if (!global.gc) {
    const { execFileSync } = await import('node:child_process');
    execFileSync(
      process.execPath,
      ['--expose-gc', '--test-name-pattern=^mounting and closing 100 editors with minimap', import.meta.filename],
      { env: { ...process.env, NODE_TEST_CONTEXT: undefined }, timeout: 20000, stdio: 'inherit' },
    );
    return;
  }
  const refs = [];
  let listener;
  let surfaceId;
  let textareaId;
  let serial = 0;
  const doc = 'SELECT id, name FROM accounts;\n'.repeat(200);
  const views = basicViews({
    postMessage(_, msg) {
      for (const op of msg.ops) {
        if (op.op !== 'insert') continue;
        const foundSurface = findNode(op.node, (n) => n.kind === 'Stack' && n.props?.layout?.width === MINIMAP_WIDTH && n.events?.includes('measure'));
        if (foundSurface) surfaceId = foundSurface.id;
        if (op.node?.children?.[0]?.kind === 'Textarea') textareaId = op.node.children[0].id;
      }
    },
    onDidReceiveMessage(_, cb) {
      listener = cb;
      return { dispose() { listener = null; } };
    },
  });
  const reg = registerHostReactView(views, 'minimap-gc', () => {
    const onChange = () => {};
    refs.push(new WeakRef(onChange));
    return jsx(PluginCodeEditor, { value: doc, height: 240, minimap: true, onChange });
  });
  t.after(() => reg.dispose());

  for (let i = 0; i < 100; i++) {
    const instanceId = `mini-${i}`;
    surfaceId = undefined;
    textareaId = undefined;
    listener({ kind: 'host-ui.open', instanceId });
    assert.ok(surfaceId && textareaId);
    listener({
      kind: 'host-ui.event',
      instanceId,
      event: {
        nodeId: 'root',
        type: 'measure',
        eventId: ++serial,
        measurements: [{ nodeId: surfaceId, left: 300, top: 0, width: MINIMAP_WIDTH, height: 240 }],
      },
    });
    listener({
      kind: 'host-ui.event',
      instanceId,
      event: { nodeId: surfaceId, type: 'pointerdown', eventId: ++serial, clientX: 320, clientY: 120 },
    });
    listener({
      kind: 'host-ui.event',
      instanceId,
      event: { nodeId: surfaceId, type: 'pointerup', eventId: ++serial, clientX: 320, clientY: 120 },
    });
    listener({ kind: 'host-ui.close', instanceId });
    listener({
      kind: 'host-ui.event',
      instanceId,
      event: { nodeId: surfaceId, type: 'pointerdown', eventId: ++serial, clientX: 320, clientY: 120 },
    });
  }
  assert.equal(refs.length, 100);
  await new Promise((resolve) => setImmediate(resolve));
  for (let pass = 0; pass < 2; pass++) await global.gc({ type: 'major', execution: 'async' });
  assert.equal(refs.filter((r) => r.deref()).length, 0);
});
