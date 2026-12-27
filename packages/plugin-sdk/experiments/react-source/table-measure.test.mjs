import { checkReleased, gcTest } from './gc-test.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { useState } from 'react';
import { jsx } from './runtime.mjs';
import { probe } from './virtual-probe.mjs';

const el = (tag, children, key, attrs) => jsx(tag, { ...attrs, children }, key);
const mono = { fontFamily: 'JetBrains Mono,monospace', fontSize: 10 };

function arrivals(key, heading = 'Gate Name', onClick) {
  const bar = el('div', [
    el('span', 'A', 'letter'),
    el('span', null, 'bar', { style: { width: 40, height: 4 } }),
  ], 'meter', { style: { display: 'flex', ...mono } });
  return el('table', [
    el('tr', [el('th', heading, 'a', { style: { fontSize: 12 } }),
      el('th', 'Time', 'b', { style: { fontSize: 12 } })], 'head'),
    el('tr', [el('td', 'C8', 'a', { style: mono, onClick }), el('td', bar, 'b')], 'row'),
  ], key, { style: { width: 65 } });
}

function samples(page) {
  return [...page.nodes.values()].filter(node => node.events?.includes('measure')).map(node => ({
    nodeId: node.id, left: 0, top: 0, height: 16,
    width: node.children[0].text.length * 6,
  }));
}

test('a single text pass sizes several tables and keeps original cell handles', () => {
  const page = probe(() => el('section', Array.from({ length: 30 }, (_, i) => arrivals(i))), 'Stack');
  try {
    const cells = page.area.children.map(table => table.children[1].children[0]);
    const batch = samples(page);
    assert.equal(batch.length, 4);
    page.send('measure', { measurements: batch });
    assert.equal(samples(page).length, 0);
    for (const [i, table] of page.area.children.entries()) {
      assert.equal(table.children[1].children[0], cells[i]);
      assert.equal(table.props.layout.minWidth, 70);
      assert.equal(cells[i].props.layout.minWidth, 24);
      assert.equal(cells[i].props.layout.width, 54);
      assert.equal(cells[i].props.justify, 'center');
      assert.equal(table.children[0].children[1].props.layout.minWidth, 46);
    }
  } finally { page.close(); }
});

test('new headings ignore stale measurements and keep a partial measurement over a redraw', () => {
  const page = probe(() => {
    const [revision, change] = useState(0);
    return arrivals('flight', revision ? 'Destination' : 'Gate Name', () => change(n => n + 1));
  }, 'Stack');
  try {
    const old = samples(page);
    const click = () => page.send('click', { nodeId: page.cells()[0].id });
    click();
    const next = samples(page);
    assert.equal(next.length, 2);
    page.send('measure', { measurements: old });
    assert.deepEqual(samples(page), next);
    page.send('measure', { measurements: [next[0]] });
    click();
    page.send('measure', { measurements: [next[1]] });
    assert.deepEqual(samples(page), []);
    assert.equal(page.cells()[0].props.layout.minWidth, 66);
    click();
    assert.deepEqual(samples(page), []);
  } finally { page.close(); }
});

test('unmounting an unfinished owner passes its slot to another table', () => {
  const page = probe(() => {
    const [open, toggle] = useState(true);
    return el('section', [
      open && arrivals('first', 'Gate Name', () => toggle(false)),
      arrivals('second', 'Terminal'),
    ]);
  }, 'Stack');
  try {
    const old = samples(page);
    page.send('click', { nodeId: page.cells()[0].id });
    assert.equal(samples(page).length, 2);
    page.send('measure', { measurements: [...old, ...samples(page)] });
    assert.equal(samples(page).length, 0);
    assert.equal(page.area.children[0].props.layout.minWidth, 94);
  } finally { page.close(); }
});

test('repeated headings preserve the widest word and excessive requests keep the fallback', () => {
  const page = probe(() => {
    const source = arrivals('flight', 'Destination');
    const [first, row] = source.props.attrs.children;
    const next = el('tr', [el('th', 'Gate', 'a', { style: { fontSize: 12 } }),
      el('th', 'Time', 'b', { style: { fontSize: 12 } })], 'second');
    return el('section', [
      el('table', [first, next, row], 'flight'),
      arrivals('queue', 'a b c d e f g h i j k l m n o p q'),
    ]);
  }, 'Stack');
  try {
    const batch = samples(page);
    assert.equal(batch.length, 3);
    page.send('measure', { measurements: batch });
    assert.deepEqual(samples(page), []);
    assert.equal(page.area.children[0].children[2].children[0].props.layout.minWidth, 66);
    assert.equal(page.area.children[1].children[1].children[0].props.layout.minWidth, 12);
  } finally { page.close(); }
});

gcTest(import.meta.filename, '100 table closures release completed, partial and queued views', async () => {
  function cycle(n) {
    const model = { count: 0 };
    const page = probe(() => el('section', [
      arrivals('main', 'Gate Name', () => ++model.count),
      arrivals('other', 'Terminal', () => ++model.count),
    ]), 'Stack');
    try {
      const batch = samples(page);
      assert.equal(batch.length, 4);
      if (n % 4) page.send('measure', { measurements: n % 4 === 1 ? batch.slice(0, 2) : batch });
      if (n % 4 === 3) {
        page.send('measure', { measurements: samples(page) });
        assert.deepEqual(samples(page), []);
      }
      return [new WeakRef(model), new WeakRef(page.area)];
    } finally { page.close(); }
  }
  const refs = Array.from({ length: 100 }, (_, n) => cycle(n)).flat();
  await checkReleased(refs);
});

test('nonwrapping actions fit beside capped text and retain their handlers', () => {
  let clicked = 0;
  const page = probe(() => el('table', [
    el('tr', [el('th', 'Name', 'a'), el('th', 'Actions', 'b')], 'header'),
    el('tr', [
      el('td', 'entry', 'a', { style: { maxWidth: 240 } }),
      el('td', el('div', ['View', false, 'Archive', '移除'].map((label, i) =>
        label && el('button', label, i, {
          onClick: () => clicked++, style: { fontSize: 12, padding: '0 8px', whiteSpace: 'nowrap' },
        })), 'buttons', { style: { display: 'flex', gap: 4 } }), 'b', { style: { padding: '0 10px' } }),
    ], 'item'),
  ], 'table', { style: { width: '100%' } }), 'Stack');
  try {
    const row = page.area.children[1];
    const action = row.children[1].children[0].children[2];
    const batch = samples(page);
    assert.equal(batch.length, 3);
    page.send('measure', { measurements: batch });
    assert.equal(samples(page).length, 0);
    assert.equal(row.children[0].props.layout.maxWidth, 240);
    const floor = 13 * 6 + 3 * 16 + 2 * 4 + 20;
    assert.equal(page.area.props.layout.minWidth, floor);
    for (const line of page.area.children)
      assert.equal(line.children[1].props.layout.minWidth, floor);
    page.send('click', { nodeId: action.id });
    assert.equal(clicked, 1);
  } finally { page.close(); }
});

test('action widths skip fixed tracks, wrapping groups and over-budget labels', () => {
  const group = (length, style = {}) => el('div', Array.from({ length }, (_, i) =>
    el('button', 'Action ' + i, i, { style: { fontSize: 12, whiteSpace: 'nowrap' } })
  ), 'buttons', { style: { display: 'flex', ...style } });
  const row = (buttons, attrs) => el('tr', [el('td', 'x', 'a'), el('td', buttons, 'b', attrs)], 'line');
  const page = probe(() => el('section', [
    el('table', row(group(2)), 'fixed', { style: { tableLayout: 'fixed' } }),
    el('table', row(group(2), { style: { width: 96 } }), 'explicit'),
    el('table', row(group(2, { flexWrap: 'wrap' })), 'wrap'),
    el('table', row(group(17)), 'large'),
  ]), 'Stack');
  try {
    assert.deepEqual(samples(page), []);
    for (const table of page.area.children)
      assert.equal(table.props.layout.minWidth, undefined);
  } finally { page.close(); }
});
