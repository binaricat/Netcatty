import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createElement as h, useLayoutEffect, useState } from 'react';
import { VirtualWindow, virtualRange } from './runtime.mjs';
import { maxExtent, scrollRequest, tracks } from './virtual-range.mjs';

import { probe } from './virtual-probe.mjs';

test('book shelf: 100k rows, selection survives scrolling, offscreen listeners are removed', () => {
  let captured, renders = 0, live = 0, selected;
  function Book({ row }) {
    renders++;
    useLayoutEffect(() => { live++; return () => { live--; }; }, []);
    return h('Text', {}, 'Book ' + row);
  }
  const page = probe(() => h(VirtualWindow, {
    rowCount: 100000, rowHeight: 24, height: 240, width: 576,
    renderCell: row => h(Book, { row }),
    onCellClick: row => { selected = row; },
    onWindowChange: snapshot => { captured = snapshot; },
  }));
  try {
    assert.equal(page.area.props.axis, 'y');
    assert.equal(live, 12);
    const stale = page.cells()[0].id;
    page.send('click', { nodeId: stale });
    assert.equal(selected, 0);
    page.scroll(0, 2400);
    assert.equal(captured.rows.first, 100);
    assert.equal(captured.rows.last, 110);
    assert.equal(live, 14);
    const target = page.cells().find(n => n.children[0].children[0].text === 'Book 101');
    page.send('click', { nodeId: target.id });
    assert.equal(selected, 101);
    page.send('click', { nodeId: stale });
    assert.equal(selected, 101);
    page.scroll(0, 2400.25);
    const atRest = renders;
    page.scroll(0, 2401);
    assert.equal(renders, atRest);
    for (let i = 0; i < 100; i++) {
      page.scroll(0, i % 2 ? 3e6 : 0);
      assert.equal(captured.rows.first, i % 2 ? 99990 : 0);
      assert.equal(live, 12);
      assert.ok(page.area.children.every(n => n.props.layout.height <= 65536));
      assert.equal(page.area.children.reduce((sum, n) => sum + n.props.layout.height, 0), 2400000);
    }
    assert.ok(page.peak() < 120);
  } finally {
    page.close();
  }
  assert.equal(live, 0);
});

test('weekly calendar: partial rows/columns, scrolling, resizing, keys and contextual mouse events', () => {
  const actions = [];
  let current, resize;
  const log = (row, col, e) => actions.push([row, col, e.type]);
  const page = probe(() => {
    const [widths, setWidths] = useState([80, 120, 160, 96, 150, 100, 120, 88]);
    resize = setWidths;
    return h(VirtualWindow, {
      rowCount: 1000, rowHeight: 24, columnWidths: widths, renderCell: (r, c) => r + '/' + c,
      onCellClick: log, onCellDoubleClick: log, onCellContextMenu: log,
      onKeyDown: e => { if (e.key === 'ArrowRight') resize(prev => [100, ...prev.slice(1)]); },
      onWindowChange: snapshot => { current = snapshot; },
    });
  });
  try {
    assert.equal(page.area.props.axis, 'both');
    assert.equal(page.cells().length, 0);
    page.measure(241, 120);
    page.scroll(201, 241);
    assert.deepEqual([current.columns.first, current.columns.last, current.rows.first, current.rows.last],
      [2, 4, 10, 16]);
    assert.deepEqual(current.columns.items[1], { index: 2, offset: 200, size: 160 });
    const target = page.cells().find(n => n.children[0].children[0].text === '10/2');
    for (const type of ['click', 'dblclick', 'contextmenu']) page.send(type, { nodeId: target.id });
    assert.deepEqual(actions, [[10, 2, 'click'], [10, 2, 'dblclick'], [10, 2, 'contextmenu']]);
    page.send('keydown', { key: 'ArrowRight' });
    assert.equal(current.columns.first, 1);
    page.measure(97, 24);
    assert.equal(current.width, 97);
    assert.equal(current.columns.items.find(c => c.index === 2).offset, 220);
    assert.ok(page.peak() < 250);
  } finally {
    page.close();
  }
});

test('the End key and a late calendar booking require bringing unseen items into view', () => {
  const rows = tracks(100000, 24), cols = tracks(1000, 96);
  assert.deepEqual(scrollRequest({ row: 99999, request: 1 }, rows, cols, 576, 240, 20, 5),
    { left: 20, top: 2399760, request: 1 });
  assert.deepEqual(scrollRequest({ column: 999, row: 199, request: 2 }, rows, cols, 576, 240, 0, 0),
    { left: 95424, top: 4560, request: 2 });
  assert.deepEqual(scrollRequest({ column: 2, row: 3, request: 3 }, rows, cols, 576, 240, 10, 10),
    { left: 10, top: 10, request: 3 });
});

test('range bounds reject excessive work, preserve exact edges and clamp after filtering', () => {
  const fixed = { count: 100, size: 30, viewport: 90, offset: 90 };
  const exact = virtualRange(fixed);
  assert.deepEqual([exact.first, exact.last, exact.before, exact.after], [3, 6, 90, 2820]);
  assert.equal(virtualRange({ ...fixed, count: 2 }).first, 0);
  assert.equal(virtualRange({ ...fixed, viewport: 0 }).items.length, 0);
  assert.equal(virtualRange({ ...fixed, count: 0 }).items.length, 0);
  for (const invalid of [{ count: -1 }, { count: maxExtent }, { size: 0 }, { size: NaN },
    { size: [] }, { viewport: Infinity }, { offset: Infinity }, { overscan: 257 },
    { count: 2000, viewport: 65536 }])
    assert.throws(() => virtualRange({ ...fixed, ...invalid }), RangeError);
});

test('an inline list of widths does not cause repeated header updates', () => {
  let updates = 0;
  const p = probe(() => {
    const [, setHeader] = useState(null);
    return h(VirtualWindow, {
      width: 270, height: 150, columnWidths: [100, 160, 80, 90],
      rowCount: 300, rowHeight: 30,
      renderCell: (r, c) => r + '/' + c,
      onWindowChange: next => { updates++; setHeader(next); },
    });
  });
  try {
    assert.equal(updates, 1);
    p.scroll(30, 96);
    assert.equal(updates, 2);
    p.scroll(30, 96);
    assert.equal(updates, 2);
  } finally { p.close(); }
});

test('scrollbar on either axis can force both tracks and the last cell stays reachable', t => {
  for (const [width, height, expectedWidth, expectedHeight] of [
    [100, 100, 100, 100],
    [99, 100, 84, 85],
    [100, 99, 85, 84],
    [115, 99, 100, 99],
    [99, 115, 99, 100],
  ]) {
    let viewport;
    const p = probe(() => h(VirtualWindow, {
      width, height, scrollbarWidth: 15, columnWidths: [50, 50], rowCount: 4, rowHeight: 25,
      scrollTo: { request: 1, row: 3, column: 1 },
      renderCell: (r, c) => r + '/' + c,
      onWindowChange: box => { viewport = box; },
    }));
    t.after(() => p.close());
    assert.equal(viewport.width, expectedWidth);
    assert.equal(viewport.height, expectedHeight);
    assert.equal(p.area.props.scrollTo.left, 100 - expectedWidth);
    assert.equal(p.area.props.scrollTo.top, 100 - expectedHeight);
    p.scroll(100, 100);
    assert.equal(viewport.scrollLeft, 100 - expectedWidth);
    assert.equal(viewport.scrollTop, 100 - expectedHeight);
  }
});

test('a fluid column fits beside its vertical track without adding a horizontal one', t => {
  let viewport;
  const p = probe(() => h(VirtualWindow, {
    width: 100, height: 90, rowCount: 4, rowHeight: 25, scrollbarWidth: 12,
    renderCell: row => row, onWindowChange: box => { viewport = box; },
  }));
  t.after(() => p.close());
  assert.equal(p.area.props.axis, 'y');
  assert.equal(viewport.columns.total, 88);
  assert.equal(viewport.height, 90);
});

test('a pinned time scale changes both track lengths but leaves data offsets relative to the cells', t => {
  let viewport;
  const p = probe(() => h(VirtualWindow, {
    stickyHeight: 25, stickyWidth: 45, width: 155, height: 124,
    rowCount: 4, rowHeight: 25, columnWidths: [50, 50], scrollbarWidth: 15,
    scrollTo: { request: 1, row: 3, column: 1 },
    renderCell: (r, c) => r + '/' + c, onWindowChange: box => { viewport = box; },
  }));
  t.after(() => p.close());
  assert.equal(viewport.width, 95);
  assert.equal(viewport.height, 84);
  assert.deepEqual(p.area.props.scrollTo, { request: 1, left: 5, top: 16 });
  assert.equal(p.area.children[0].props.layout.height, 25);
  p.scroll(100, 100);
  assert.equal(viewport.scrollTop, 16);
  assert.equal(viewport.scrollLeft, 5);
  assert.equal(viewport.rows.items.at(-1).offset, 75);
});
