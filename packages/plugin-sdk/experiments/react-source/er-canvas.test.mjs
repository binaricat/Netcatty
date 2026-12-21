import { createElement as h, useState } from 'react';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { PluginErCanvas } from './runtime.mjs';
import { probe } from './virtual-probe.mjs';

const tables = [
  { schema: 's', name: 'albums', columns: [{ name: 'id', type: 'integer', isPk: true }] },
  { schema: 's', name: 'photos', columns: [
    { name: 'title', type: 'character varying', nullable: true },
    { name: 'album_id', type: 'integer', isFk: true, isPk: true },
  ] },
];
const relations = [{ fromTable: 's.photos', fromColumn: 'album_id', toTable: 'albums', toColumn: 'id', onDelete: 'CASCADE' }];

function open(t, data = { tables, relations }) {
  const log = [];
  let pending;
  const root = probe(() => {
    const [props, update] = useState(data);
    return h(PluginErCanvas, { ...props,
      onTableClick: info => log.push(['click', info]),
      onTableDoubleClick: info => log.push(['double', info]),
      onShortcut: info => {
        if (!pending) return log.push(['shortcut', info]);
        update(pending);
        pending = null;
      },
      onExportSvg: info => log.push(['export', info.svg]),
    });
  }, 'Stack');
  t.after(() => root.close());
  const nodes = () => [...root.nodes.values()];
  const stage = nodes().find(n => n.props?.layout?.cursor === 'grab');
  const send = (type, data) => root.send(type, { nodeId: stage.id, ...data });
  const measured = nodes().filter(n => n.events?.includes('measure'));
  send('measure', { measurements: measured.map(n => ({ nodeId: n.id, width: 1000, height: 600, left: 50, top: 32 })) });
  const pointer = (type, x, y, extra) => send(type, { x: x + 50, y: y + 32, ...extra });
  const button = title => root.send('click', { nodeId: nodes().find(n => n.props?.title === title).id });
  const cards = () => nodes().filter(n => n.props?.layout?.cursor === 'pointer').map(n => n.props.layout);
  const text = name => nodes().find(n => n.text === name);
  const curve = () => nodes().flatMap(n => n.props?.layout?.drawing ?? []).find(d => d.points.length === 50);
  function replace(next) {
    // Dispatch within the same synchronous event boundary as a real filter change.
    pending = next;
    send('keydown', { key: 'k', ctrlKey: true });
  }
  return { ...root, cards, text, pointer, log, curve, key: data => send('keydown', data), button, replace };
}

test('photo library: hover labels, click, drag, pan, anchored zoom, reset and export', t => {
  const p = open(t);
  assert.equal(p.cards().length, 2);
  assert.ok(p.text('PK') && p.text('FK') && p.text('varchar?'));
  const first = p.cards()[0];
  const line = p.curve();
  assert.ok(line);
  p.pointer('pointermove', line.points[24], line.points[25]);
  assert.ok(p.text('album_id -> id (ON DELETE CASCADE)'));
  const x = first.left + 12, y = first.top + 12;
  p.pointer('pointerdown', x, y);
  p.pointer('pointerup', x, y);
  p.pointer('dblclick', x, y);
  p.key({ key: 'z', ctrlKey: true });
  assert.deepEqual(p.log, [
    ['click', { schema: 's', table: 'albums' }],
    ['double', { schema: 's', table: 'albums' }],
    ['shortcut', { shortcut: 'mod+z' }],
  ]);
  assert.notEqual(p.curve().colorRgba, line.colorRgba);
  p.pointer('pointerdown', x, y);
  p.pointer('pointermove', x + 23, y + 46);
  p.pointer('pointerup', x + 23, y + 46);
  assert.equal(p.log.length, 3);
  assert.equal(p.cards()[0].left - first.left, 23);
  assert.equal(p.cards()[0].top - first.top, 46);
  p.button('Export SVG');
  const svg = p.log.pop()[1];
  assert.match(svg, /translate\(60, 80\)/);
  assert.match(svg, /<mask id="er-edges"/);
  assert.match(svg, /s.photos/);
  p.button('Reset layout');
  assert.equal(p.cards()[0].left, first.left);
  p.pointer('wheel', first.left, first.top, { deltaY: -20 });
  assert.ok(Math.abs(p.cards()[0].left - first.left) < 1e-5);
  assert.ok(p.cards()[0].width > first.width);
  p.button('Fit to view');
  assert.equal(p.cards()[0].width, first.width);
  p.pointer('pointerdown', 20, 20);
  p.pointer('pointermove', 50, 60);
  p.pointer('pointercancel', 50, 60);
  p.pointer('pointermove', 350, 320);
  assert.equal(p.cards()[0].left - first.left, 30);
  p.button('Zoom out');
  p.button('Zoom in');
  assert.ok(Math.abs(p.cards()[0].width - first.width) < 1e-5);
});

test('garden inventory: no stale selection after cancel, filtering or closing during capture', t => {
  const entry = { name: '__proto__', columns: [{ name: '<seed & "leaf">', type: 'TEXT' }] };
  const p = open(t, { tables: [entry], relations: [] });
  const card = p.cards()[0];
  const at = [card.left + 10, card.top + 12];
  p.pointer('pointerdown', ...at);
  p.pointer('pointercancel', ...at);
  p.pointer('pointerup', ...at);
  assert.deepEqual(p.log, []);
  p.button('Export SVG');
  const svg = p.log.pop()[1];
  assert.ok(svg.includes('&lt;seed &amp; &quot;leaf&quot;&gt;'));
  assert.ok(!svg.includes('NaN') && !svg.includes('<seed'));
  p.pointer('pointerdown', ...at);
  p.replace({ tables: [], relations: [] });
  p.pointer('pointerup', ...at);
  assert.deepEqual(p.log, []);
  assert.ok(p.text('No tables to visualize'));
  p.replace({ tables: [entry], relations: [] });
  p.pointer('pointerdown', ...at);
});

test('deep catalog only mounts visible rows and survives repeated out-of-bounds drags', t => {
  const columns = Array.from({ length: 8000 }, (_, n) => ({ name: 'section_' + n, type: 'TEXT' }));
  const p = open(t, { tables: [{ name: 'catalog', columns }], relations: [] });
  assert.ok(p.cards().length === 1);
  for (let n = 0; n < 100; n++) {
    p.pointer('pointerdown', 20, 20);
    p.pointer('pointermove', 20, -900);
    p.pointer('pointerup', 20, -900);
    p.button('Fit to view');
  }
  assert.ok(p.peak() < 700);
  assert.deepEqual(p.log, []);
});

test('crowded schedule shares the row budget, preserves every column on export and hits only painted cards', t => {
  const columns = Array.from({ length: 150 }, (_, i) => ({ name: 'day_' + i, type: 'TEXT', isFk: true, isPk: true }));
  const grid = Array.from({ length: 16 }, (_, i) => ({ name: 'edge-' + i, columns }));
  const p = open(t, { tables: grid, relations: [] });
  const visible = () => [...p.nodes.values()].filter(n => n.props?.layout?.cursor === 'pointer');
  assert.equal(visible().length, 8);
  for (const card of visible()) assert.ok(card.children.some(c => c.props.layout.tooltip?.startsWith('day_')));
  assert.ok(p.peak() < 2400);
  p.button('Export SVG');
  assert.ok(p.log.pop()[1].includes('day_149'));
  const pile = Array.from({ length: 90 }, (_, i) => ({ name: 'slot-' + i, x: 40, y: 40,
    columns: [{ name: 'event\n name', type: 'TEXT' }] }));
  p.replace({ tables: pile, relations: [] });
  assert.ok(visible().length > 0);
  assert.ok(p.text('slot-89'));
  assert.equal(visible().at(-1).children.at(-1).props.layout.tooltip, 'event  name: TEXT NOT NULL');
  p.pointer('pointerdown', 500, 300);
  p.pointer('pointerup', 500, 300);
  assert.deepEqual(p.log, [['click', { table: 'slot-89' }]]);
});
