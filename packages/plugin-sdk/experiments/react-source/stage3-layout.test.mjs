import assert from 'node:assert/strict';
import { test } from 'node:test';
import { useState } from 'react';
import { jsx, PluginPopover, registerHostReactView } from './runtime.mjs';
import { compileRules } from './style.mjs';
import { basicViews } from './boundary.mjs';

function findNode(root, predicate) {
  if (!root || typeof root !== 'object') return null;
  if (predicate(root)) return root;
  for (const child of root.children ?? []) {
    const found = findNode(child, predicate);
    if (found) return found;
  }
  return null;
}

test('continuous viewport resize keeps open popovers clamped, isolates container queries, and updates responsive drawers cleanly', async (t) => {
  const css = `
    .shell { display: flex; width: 100%; height: 100%; position: relative; }
    .drawer { width: 320px; flex-shrink: 0; }
    @media (max-width: 780px) {
      .drawer { position: absolute; top: 0; right: 0; bottom: 0; z-index: 30; }
    }
    .menu-item { padding-right: 12px; }
    @container (max-width: 220px) {
      .menu-item { padding-right: 4px; }
    }
  `;
  const rules = compileRules(css, 'resize.css', []);
  const messages = [];
  let receive;
  let dismissals = 0;
  const views = basicViews({
    onDidReceiveMessage(_, fn) {
      receive = fn;
      return { dispose() { receive = undefined; } };
    },
    postMessage(_, msg) { messages.push(msg); },
  });
  const reg = registerHostReactView(views, 'resize-view', () => {
    const [open, setOpen] = useState(true);
    return jsx('div', {
      className: 'shell',
      children: [
        jsx('button', { id: 'menu-btn', children: 'Menu' }, 'btn'),
        jsx('aside', { className: 'drawer', children: 'Drawer' }, 'drawer'),
        jsx(PluginPopover, {
          anchor: 'menu-btn',
          open,
          width: 260,
          maxHeight: 320,
          onClose: () => { dismissals++; setOpen(false); },
          children: jsx('span', { className: 'menu-item', children: 'Action' }),
        }, 'anchored'),
        jsx(PluginPopover, {
          anchor: 'ctx',
          anchorX: 960,
          anchorY: 540,
          open,
          width: 220,
          onClose: () => { dismissals++; setOpen(false); },
          children: jsx('span', { className: 'menu-item', children: 'Context' }),
        }, 'coord'),
      ],
    });
  }, rules);
  t.after(() => reg.dispose());

  const instanceId = 'v1';
  receive({ kind: 'host-ui.open', instanceId });
  const initialRoot = messages[0].ops[0].node;
  const drawerId = initialRoot.children[1].id;
  const anchoredPopover = initialRoot.children[2];
  const coordPopover = initialRoot.children[3];
  const portalWrapper = anchoredPopover.children[0];
  const menuItem = portalWrapper.children[0];
  assert.equal(anchoredPopover.props.anchor, 'menu-btn');
  assert.equal(coordPopover.props.anchorX, 960);
  assert.equal(coordPopover.props.anchorY, 540);
  assert.equal(initialRoot.children[1].props.layout.absolute, undefined);

  // Continuously resize 1100 -> 900 -> 760 -> 600 -> 360 -> 760 -> 1100 while popovers & drawer stay open.
  const widths = [1100, 900, 760, 600, 360, 760, 1100];
  const heights = [720, 640, 560, 420, 300, 560, 720];
  let eventId = 0;
  for (let i = 0; i < widths.length; i++) {
    messages.length = 0;
    const w = widths[i], h = heights[i];
    receive({ kind: 'host-ui.viewport', instanceId, width: w, height: h });
    const ops = messages.flatMap((m) => m.ops);
    const coordUpdate = ops.findLast((op) => op.op === 'replaceProps' && op.nodeId === coordPopover.id);
    if (w < 960 || h < 540) {
      assert.ok(coordUpdate, `expected coordinate clamp at ${w}x${h}`);
      assert.equal(coordUpdate.props.anchorX, Math.min(960, w));
      assert.equal(coordUpdate.props.anchorY, Math.min(540, h));
    }
    const drawerUpdate = ops.findLast((op) => op.op === 'replaceProps' && op.nodeId === drawerId);
    if (w === 760 && widths[i - 1] > 780) {
      assert.equal(drawerUpdate?.props.layout.absolute, true);
      assert.equal(drawerUpdate?.props.layout.occlude, true);
    }
    if (w === 1100 && i > 0) {
      assert.equal(drawerUpdate?.props.layout.absolute, undefined);
      assert.equal(coordUpdate?.props.anchorX, 960);
      assert.equal(coordUpdate?.props.anchorY, 540);
    }
  }

  // Transient zero/non-finite portal measurement must not falsely flip @container rules inside the popover.
  messages.length = 0;
  receive({
    kind: 'host-ui.event',
    instanceId,
    event: {
      type: 'measure',
      nodeId: 'root',
      eventId: ++eventId,
      measurements: [{ nodeId: portalWrapper.id, left: 10, top: 20, width: 0, height: 0 }],
    },
  });
  await new Promise((r) => setImmediate(r));
  assert.ok(!messages.flatMap((m) => m.ops).some((op) => op.nodeId === menuItem.id && op.props?.layout?.pr === 4));

  // Valid narrow portal measurement updates @container cleanly.
  messages.length = 0;
  receive({
    kind: 'host-ui.event',
    instanceId,
    event: {
      type: 'measure',
      nodeId: 'root',
      eventId: ++eventId,
      measurements: [{ nodeId: portalWrapper.id, left: 10, top: 20, width: 200, height: 80 }],
    },
  });
  await new Promise((r) => setImmediate(r));
  assert.ok(messages.flatMap((m) => m.ops).some((op) => op.nodeId === menuItem.id && op.props?.layout?.pr === 4));

  // Dismiss closes both popovers cleanly and ignores stale events afterward.
  receive({ kind: 'host-ui.event', instanceId, event: { type: 'dismiss', nodeId: anchoredPopover.id, eventId: ++eventId } });
  assert.equal(dismissals, 1);
  receive({ kind: 'host-ui.event', instanceId, event: { type: 'dismiss', nodeId: anchoredPopover.id, eventId: ++eventId } });
  assert.equal(dismissals, 1);
  receive({ kind: 'host-ui.close', instanceId });
});

test('100 continuous resize + popover open/close cycles release all callbacks without leaking', async (t) => {
  if (!global.gc) {
    const { execFileSync } = await import('node:child_process');
    execFileSync(
      process.execPath,
      ['--expose-gc', '--test-name-pattern=^100 continuous resize', import.meta.filename],
      { env: { ...process.env, NODE_TEST_CONTEXT: undefined }, timeout: 20000, stdio: 'inherit' },
    );
    return;
  }
  const refs = [];
  let receive;
  const reg = registerHostReactView(
    basicViews({
      onDidReceiveMessage(_, fn) { receive = fn; return { dispose() { receive = undefined; } }; },
      postMessage() {},
    }),
    'resize-gc',
    () => {
      const onClose = () => {};
      refs.push(new WeakRef(onClose));
      return jsx('div', {
        children: [
          jsx('button', { id: 'trigger', children: 'Open' }, 'b'),
          jsx(PluginPopover, { anchor: 'trigger', anchorX: 800, anchorY: 500, open: true, onClose, children: 'Item' }, 'p'),
        ],
      });
    },
    [],
  );
  t.after(() => reg.dispose());
  for (let i = 0; i < 100; i++) {
    const instanceId = `r-${i}`;
    receive({ kind: 'host-ui.open', instanceId });
    for (const width of [1100, 760, 520, 900]) {
      receive({ kind: 'host-ui.viewport', instanceId, width, height: 480 });
    }
    receive({ kind: 'host-ui.close', instanceId });
  }
  assert.equal(refs.length, 500);
  await new Promise((r) => setImmediate(r));
  for (let pass = 0; pass < 2; pass++) await global.gc({ type: 'major', execution: 'async' });
  assert.equal(refs.filter((r) => r.deref()).length, 0);
});

test('dual-axis scrollbars isolate corner color and independent axis min-thumb while single-axis omits corner', (t) => {
  const css = `
    .both { overflow: auto; }
    .both::-webkit-scrollbar { width: 8px; height: 8px; }
    .both::-webkit-scrollbar-track { background: #102030; }
    .both::-webkit-scrollbar-corner { background: #40506080; }
    .both::-webkit-scrollbar-thumb { min-width: 48px; min-height: 24px; background: #aabbcc; border-radius: 999px; }
    .equal { overflow: auto; }
    .equal::-webkit-scrollbar-thumb { min-width: 32px; min-height: 32px; }
    .single-y { overflow-y: auto; }
    .single-y::-webkit-scrollbar-corner { background: #ff0000; }
    .single-y::-webkit-scrollbar-thumb { min-width: 90px; min-height: 28px; }
  `;
  const diagnostics = [];
  const rules = compileRules(css, 'scroll.css', diagnostics);
  assert.deepEqual(diagnostics, []);
  let receive, tree;
  const reg = registerHostReactView(
    basicViews({
      onDidReceiveMessage(_, fn) { receive = fn; return { dispose() { receive = undefined; } }; },
      postMessage(_, msg) { tree ??= msg.ops[0].node; },
    }),
    'scroll-view',
    () => jsx('main', {
      children: [
        jsx('div', { className: 'both', children: 'Dual' }, 'both'),
        jsx('div', { className: 'equal', children: 'Equal' }, 'equal'),
        jsx('div', { className: 'single-y', children: 'Vert' }, 'vert'),
      ],
    }),
    rules,
  );
  t.after(() => { receive?.({ kind: 'host-ui.close', instanceId: 's' }); reg.dispose(); });
  receive({ kind: 'host-ui.open', instanceId: 's' });
  const [both, equal, vert] = tree.children.map((n) => n.props);
  assert.equal(both.axis, 'both');
  assert.equal(both.scrollbarWidth, 8);
  assert.equal(both.scrollbarCornerRgba, 0x40506080);
  assert.equal(both.scrollbarThumbMinWidth, 48);
  assert.equal(both.scrollbarThumbMinHeight, 24);
  assert.equal(both.scrollbarThumbMinLength, undefined);
  assert.equal(both.scrollbarThumbRadius, 24);
  assert.equal(equal.scrollbarThumbMinLength, 32);
  assert.equal(equal.scrollbarThumbMinWidth, undefined);
  assert.equal(equal.scrollbarThumbMinHeight, undefined);
  assert.equal(vert.axis, 'y');
  assert.equal(vert.scrollbarCornerRgba, undefined);
  assert.equal(vert.scrollbarThumbMinLength, 28);
});

test('auto-column mixed grids shrink truncating long values without clipping sibling controls and keep multi-row alignment', (t) => {
  const css = `
    .single { display: grid; grid-template-columns: auto 1fr 28px; gap: 6px; align-items: center; }
    .trunc { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .multi { display: grid; grid-template-columns: auto 1fr 28px; gap: 6px; }
    .mono { font-family: var(--font-mono, monospace); font-size: 12px; max-width: 240px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  `;
  const rules = compileRules(css, 'grid-long.css', []);
  let receive, tree;
  const reg = registerHostReactView(
    basicViews({
      onDidReceiveMessage(_, fn) { receive = fn; return { dispose() { receive = undefined; } }; },
      postMessage(_, msg) { tree ??= msg.ops[0].node; },
    }),
    'grid-view',
    () => jsx('main', {
      children: [
        jsx('div', {
          className: 'single',
          children: [
            jsx('span', { className: 'trunc', children: '很长很长的中文列名称_very_long_proportional_column_identifier_that_must_truncate' }, 'a'),
            jsx('div', { children: 'Detail' }, 'b'),
            jsx('button', { children: '×' }, 'c'),
          ],
        }, 'single-trunc'),
        jsx('div', {
          className: 'single',
          children: [
            jsx('button', { children: 'Keep' }, 'a'),
            jsx('div', { children: 'Detail' }, 'b'),
            jsx('button', { children: '×' }, 'c'),
          ],
        }, 'single-btn'),
        jsx('div', {
          className: 'multi',
          children: [
            jsx('span', { className: 'mono', children: 'short_col' }, 'r1a'),
            jsx('div', { children: 'v1' }, 'r1b'),
            jsx('button', { children: '×' }, 'r1c'),
            jsx('span', { className: 'mono', children: 'extremely_long_database_column_name_exceeding_two_hundred_forty_pixels_easily' }, 'r2a'),
            jsx('div', { children: 'v2' }, 'r2b'),
            jsx('button', { children: '×' }, 'r2c'),
          ],
        }, 'multi'),
      ],
    }),
    rules,
  );
  t.after(() => { receive?.({ kind: 'host-ui.close', instanceId: 'g' }); reg.dispose(); });
  receive({ kind: 'host-ui.open', instanceId: 'g' });
  const [singleTrunc, singleBtn, multi] = tree.children;

  // Truncating auto column shrinks cleanly (minWidth: 0, flexShrink: 1) while sibling 28px control stays intact.
  assert.deepEqual(singleTrunc.children[0].props.layout, { minWidth: 0, flexShrink: 1 });
  assert.deepEqual(singleTrunc.children[1].props.layout, { flex: 1, minWidth: 0 });
  assert.deepEqual(singleTrunc.children[2].props.layout, { width: 28, flexShrink: 0 });

  // Unclipped button in auto column preserves flexShrink: 0.
  assert.deepEqual(singleBtn.children[0].props.layout, { flexShrink: 0 });

  // Multi-row mixed grid clamps long mono auto column to max-width (240px) with minWidth: 0, flexShrink: 1 across all rows.
  assert.equal(multi.children.length, 2);
  for (const row of multi.children) {
    assert.deepEqual(row.children[0].props.layout, { width: 240, minWidth: 0, flexShrink: 1 });
    assert.deepEqual(row.children[1].props.layout, { flex: 1, minWidth: 0 });
    assert.deepEqual(row.children[2].props.layout, { width: 28, flexShrink: 0 });
  }
});
