import { checkReleased, gcTest } from './gc-test.mjs';
import { createElement as h, useState } from 'react';
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { PluginDataGrid } from './runtime.mjs';
import { probe } from './virtual-probe.mjs';

const columns = [
  { name: 'id', type: 'int', primaryKey: true, nullable: false, width: 40 },
  { name: 'hidden' },
  { name: 'title', type: 'text', width: 140 },
  { name: 'link', sortable: false, foreignKey: { table: 'group', column: 'id', schema: 's' } },
];
const rows = [[1, 'secret', 'Atlas', 9], { id: 2, title: null, link: null }, [3, 'secret', 'Done', 8]];
function setup(t, initial = {}, clipboard) {
  const log = [];
  const events = ['CellEdit', 'CellSelect', 'CellDoubleClick', 'CellContextMenu', 'CellCopy', 'SortChange',
    'Shortcut', 'RowSelect', 'FkJump'];
  const callbacks = Object.fromEntries(events.map(name => ['on' + name, e => log.push([name, e])]));
  let update, pending;
  const p = probe(() => {
    const [props, set] = useState({ columns, rows, hiddenColumns: ['hidden'], ...initial });
    update = patch => set(prev => ({ ...prev, ...patch }));
    return h(PluginDataGrid, {
      ...callbacks, ...props,
      onShortcut: e => pending ? update(pending) : (props.onShortcut ?? callbacks.onShortcut)?.(e),
      onRowSelect: e => { callbacks.onRowSelect(e); update(e); },
      onCellEdit: e => {
        callbacks.onCellEdit(e);
        update({ dirtyCells: { ...props.dirtyCells, [e.rowIndex + ':' + e.colName]: e.value } });
      },
    });
  }, 'Stack', clipboard);
  t.after(() => p.close());
  const all = () => [...p.nodes.values()];
  const get = kind => all().find(n => n.kind === kind);
  const area = get('ScrollArea');
  const send = (n, type, event = {}) => {
    assert.ok(n, 'missing target for ' + type);
    p.send(type, { ...event, nodeId: n.id });
  };
  const measure = (width, height) => send(area, 'measure', { measurements: [{
    nodeId: area.id, width, height, top: 0, left: 0,
  }] });
  if (area) measure(420, 120);
  const byTitle = title => all().find(n => n.props?.layout?.tooltip === title);
  const text = value => all().find(n => n.text === value);
  const cell = (r, c) => area.children.filter(n => n.children?.some(i => i.events?.includes('dblclick')))[r]
    ?.children.filter(n => n.events?.includes('dblclick'))[c];
  const key = (key, args = {}) => send(get('Input') || area, 'keydown', { key, ...args });
  return { ...p, send, area, log, get, cell, byTitle, key, text, all, measure,
    update(patch) {
      // Apply the update synchronously inside a host event.
      pending = patch;
      key('s', { ctrlKey: true });
      pending = undefined;
    },
    scroll: (scrollLeft, scrollTop) => send(area, 'scroll', { scrollLeft, scrollTop }) };
}

test('queued events and the active cell cannot cross a keyed row replacement', t => {
  const p = setup(t, { rows: [rows[1]], rowKeyField: 'id' });
  const old = p.cell(0, 1);
  const marker = p.byTitle('Select row 1');
  p.send(old, 'click');
  p.update({ rows });
  p.log.length = 0;
  p.send(old, 'click');
  p.send(old, 'dblclick');
  p.send(old, 'contextmenu');
  p.send(marker, 'change');
  p.key('c', { ctrlKey: true });
  assert.deepEqual(p.log, []);
  p.send(p.cell(1, 1), 'click');
  assert.deepEqual(p.log, [['CellSelect', { rowIndex: 1, colName: 'title', value: null }]]);
});

test('a hidden key distinguishes replacement rows without cancelling same-row edits', t => {
  const p = setup(t, { editable: true, rows: [[1, 42, 'Alpha']], rowKeyField: 'hidden' });
  p.send(p.cell(0, 1), 'dblclick');
  const input = p.get('Input');
  p.send(input, 'input', { value: 'draft' });
  p.update({ rows: [[1, 42, 'sample']] });
  assert.equal(p.get('Input').props.value, 'draft');
  p.update({ rows: [[1, '42', 'replacement']] });
  assert.equal(p.get('Input'), undefined);
  p.send(input, 'focusout');
  p.key('Delete');
  assert.deepEqual(p.log, []);
});

test('row selection anchors expire when another item takes the same position', t => {
  const p = setup(t, { rowKeyField: 'id' });
  p.send(p.byTitle('Select row 1'), 'change');
  p.update({ rows: [rows[1], rows[0], rows[2]], selectedRowIndices: [] });
  p.send(p.byTitle('Select row 3'), 'pointerdown', { shiftKey: true });
  p.send(p.byTitle('Select row 3'), 'change');
  assert.deepEqual(p.log.at(-1), ['RowSelect', { selectedRowIndices: [2] }]);
});

test('composite primary keys include hidden columns and preserve component boundaries', t => {
  const cols = columns.map(c => c.name === 'hidden' ? { ...c, primaryKey: true } : c);
  const p = setup(t, { columns: cols, editable: true, rows: [['a:b', 'c', 'first']] });
  const old = p.cell(0, 1);
  p.send(old, 'dblclick');
  const input = p.get('Input');
  p.send(input, 'input', { value: 'draft' });
  p.update({ rows: [['a:b', 'c', 'changed']] });
  assert.equal(p.get('Input').props.value, 'draft');
  p.update({ rows: [['a:b', 'd', 'other']] });
  assert.equal(p.get('Input'), undefined);
  p.send(input, 'focusout');
  p.update({ rows: [{ id: 'a', hidden: 'b:c', title: 'third' }] });
  p.send(old, 'dblclick');
  assert.equal(p.get('Input'), undefined);
  assert.deepEqual(p.log, []);
});

test('array rows with a binary primary key distinguish byte changes on refresh', t => {
  const p = setup(t, { rows: [[new Uint8Array([0, 255]), '', 'sample']] });
  const old = p.cell(0, 1);
  p.update({ rows: [[new Uint8Array([0, 255]), '', 'same']] });
  assert.equal(p.cell(0, 1).id, old.id);
  p.update({ rows: [[new Uint8Array([0, 254]), '', 'different']] });
  p.send(old, 'contextmenu');
  assert.deepEqual(p.log, []);
});

test('explicit row key takes priority over primary key metadata', t => {
  const p = setup(t, { rowKeyField: 'token', rows: [{ id: 1, token: 'stable', title: 'A' }] });
  const old = p.cell(0, 1);
  p.update({ rows: [{ id: 2, token: 'stable', title: 'B' }] });
  assert.equal(p.cell(0, 1).id, old.id);
  p.update({ rows: [{ id: 2, token: 'different', title: 'C' }] });
  p.send(old, 'click');
  assert.deepEqual(p.log, []);
});

test('read-only results preserve raw values, original ordinals, mouse coordinates and sort intent', t => {
  const p = setup(t, { sort: { column: 'title', direction: 'asc' } });
  assert.ok(!p.text('secret') && p.text('Atlas') && p.text('NULL'));
  p.send(p.cell(0, 1), 'click');
  p.send(p.cell(0, 1), 'dblclick');
  p.send(p.cell(1, 1), 'contextmenu', { x: 114.7, y: 52.3 });
  p.send(p.byTitle('Jump to s.group.id = 9'), 'click');
  const title = p.byTitle('title (text)');
  p.send(title, 'click');
  p.send(title, 'click');
  p.key('Enter');
  p.key('Delete');
  assert.equal(p.get('Input'), undefined);
  assert.deepEqual(p.log, [
    ['CellSelect', { rowIndex: 0, colName: 'title', value: 'Atlas' }],
    ['CellDoubleClick', { rowIndex: 0, colName: 'title', value: 'Atlas' }],
    ['CellContextMenu', { rowIndex: 1, colName: 'title', x: 115, y: 52 }],
    ['FkJump', { rowIndex: 0, colName: 'link', value: 9, targetTable: 'group', targetColumn: 'id', targetSchema: 's' }],
    ['SortChange', { column: 'title', direction: 'desc' }],
  ]);
  assert.equal(p.cell(0, 0).props.layout.width, 68);
  const grip = p.all().find(n => n.props?.layout?.cursor === 'col-resize');
  p.send(grip, 'pointerdown', { x: 100, pointerId: 42 });
  p.send(grip, 'pointermove', { x: 210, pointerId: 41 });
  assert.equal(p.cell(0, 0).props.layout.width, 68);
  p.send(grip, 'pointermove', { x: 210, pointerId: 42 });
  p.send(grip, 'pointerup', { x: 210, pointerId: 42 });
  p.send(grip, 'pointermove', { x: 900, pointerId: 42 });
  assert.equal(p.cell(0, 0).props.layout.width, 178);
});

test('editable results commit once, cancel, tab between cells and protect deleted/non-null cells', t => {
  const p = setup(t, { editable: true, deletedRowIndices: [2], insertedRows: [[4, 'x', 'New']] });
  p.send(p.cell(0, 1), 'dblclick');
  const field = p.get('Input');
  assert.equal(field.props.value, 'Atlas');
  p.send(field, 'input', { value: '修改' });
  p.key('Tab');
  p.send(field, 'focusout');
  assert.ok(p.text('修改'));
  assert.equal(p.get('Input').props.value, '9');
  p.key('Escape');
  assert.equal(p.get('Input'), undefined);
  p.key('ArrowLeft');
  p.key('F2');
  p.send(p.get('Input'), 'input', { value: 'discard' });
  p.key('Escape');
  assert.ok(p.text('修改'));
  p.key('Enter');
  p.send(p.byTitle('Set value to NULL'), 'pointerdown');
  p.key('ArrowLeft');
  p.key('Backspace');
  p.send(p.cell(2, 1), 'dblclick');
  assert.equal(p.get('Input'), undefined);
  p.send(p.cell(3, 1), 'dblclick');
  p.send(p.get('Input'), 'input', { value: 'Newer' });
  p.send(p.get('Input'), 'focusout');
  p.key('Delete');
  assert.deepEqual(p.log, [
    ['CellEdit', { rowIndex: 0, colName: 'title', isNull: false, value: '修改' }],
    ['CellEdit', { rowIndex: 0, colName: 'title', isNull: true, value: null }],
    ['CellDoubleClick', { rowIndex: 2, colName: 'title', value: 'Done' }],
    ['CellEdit', { rowIndex: 3, colName: 'title', isNull: false, value: 'Newer' }],
    ['CellEdit', { rowIndex: 3, colName: 'title', isNull: true, value: null }],
  ]);
});

test('row range selection and copy use only visible columns and pending edits', t => {
  const p = setup(t, { dirtyCells: { '0:title': 'Changed' } });
  p.send(p.cell(1, 1), 'click');
  p.key('c', { ctrlKey: true });
  assert.deepEqual(p.log.at(-1), ['CellCopy', { text: 'NULL', rowIndex: 1, colName: 'title', rowIndices: [1] }]);
  p.send(p.byTitle('Select row 1'), 'change');
  p.send(p.byTitle('Select row 3'), 'pointerdown', { shiftKey: true });
  p.send(p.byTitle('Select row 3'), 'change');
  p.key('C', { metaKey: true });
  assert.deepEqual(p.log.at(-1), ['CellCopy', {
    text: '1\tChanged\t9\n2\tNULL\tNULL\n3\tDone\t8', rowIndex: 1, colName: 'title', rowIndices: [0, 1, 2],
  }]);
  p.send(p.byTitle('Select all rows'), 'change');
  assert.deepEqual(p.log.at(-1), ['RowSelect', { selectedRowIndices: [] }]);
  p.key('z', { metaKey: true, shiftKey: true });
  p.key('s', { ctrlKey: true });
  assert.deepEqual(p.log.slice(-2), [['Shortcut', { shortcut: 'mod+shift+z' }], ['Shortcut', { shortcut: 'mod+s' }]]);
});

test('sticky labels follow a narrow viewport and edits survive travel without retaining old cells', t => {
  const p = setup(t, { editable: true, rows: Array.from({ length: 10000 }, (_, i) => [i, 0, 'item ' + i, null]) });
  p.measure(140, 60 + 34);
  p.send(p.cell(0, 1), 'dblclick');
  p.send(p.get('Input'), 'input', { value: 'Saved' });
  p.key('Enter');
  for (let i = 0; i < 40; i++) {
    p.scroll(224, 299940);
    assert.ok(!p.text('Saved') && p.text('item 9999'));
    assert.ok(p.byTitle('Select row 10000'));
    p.scroll(0, 0);
    assert.ok(p.text('Saved') && !p.text('item 9999'));
  }
  assert.ok(p.peak() < 250);
  p.key('ArrowRight');
  assert.equal(p.area.props.scrollTo.left, 208);
  p.key('ArrowDown');
  p.key('ArrowDown');
  // Three 30px rows in a 60px pane with a 15px horizontal track.
  assert.equal(p.area.props.scrollbarWidth, 15);
  assert.equal(p.area.props.scrollTo.top, 90 - (60 - 15));
});

test('empty and loading messages remain visible when all columns are hidden', t => {
  const p = setup(t, { columns: [], loading: true, emptyMessage: 'No columns' });
  assert.ok(p.text('No columns'));
  assert.ok(p.text('Loading...'));
});

test('clipped display does not change the edit value or copy payload', t => {
  const long = 'x'.repeat(255) + '🌐' + '\n' + 'y'.repeat(10000);
  const p = setup(t, { rows: [[7, '', long]], editable: true });
  assert.ok(p.text('x'.repeat(255) + '…'));
  p.send(p.cell(0, 1), 'click');
  p.key('c', { ctrlKey: true });
  assert.equal(p.log.at(-1)[1].text, long);
  p.key('Enter');
  const input = p.get('Input');
  assert.equal(input.props.value, long);
  assert.equal(input.props.layout.tabIndex, 0);
  p.key('z', { metaKey: true });
  assert.equal(p.log.length, 2);
  p.key('s', { metaKey: true });
  assert.deepEqual(p.log.at(-1), ['Shortcut', { shortcut: 'mod+s' }]);
  p.key('Escape');
  assert.ok(p.area.props.layout.autoFocus);
  assert.equal(p.get('Input'), undefined);
});

test('keyboard selection reaches the final gutter when the viewport is scrolled', t => {
  const p = setup(t, { rows: Array.from({length: 1000}, (_, i) => ({ id: i })) });
  p.scroll(0, 30000);
  const last = p.byTitle('Select row 1000');
  assert.equal(last.props.layout.tabIndex, 0);
  for (const [count, selectedRowIndices] of [[0, [999]], [1, []]]) {
    p.send(last, 'keydown', { key: ' ' });
    p.send(last, 'keydown', { key: ' ', repeat: true });
    assert.equal(p.log.length, count);
    // The native checkbox emits one change on Space release.
    p.send(last, 'change');
    assert.equal(p.log.length, count + 1);
    assert.deepEqual(p.log.at(-1), ['RowSelect', { selectedRowIndices }]);
  }
});

test('Space preserves range selection only for the active row marker', t => {
  const p = setup(t);
  const first = p.byTitle('Select row 1');
  const last = p.byTitle('Select row 3');
  p.send(first, 'change');
  p.send(last, 'keydown', { key: ' ', shiftKey: true });
  p.send(last, 'keydown', { key: ' ', repeat: true });
  p.send(last, 'change');
  assert.deepEqual(p.log.at(-1), ['RowSelect', { selectedRowIndices: [0, 1, 2] }]);
  p.send(first, 'keydown', { key: ' ', shiftKey: true });
  p.send(first, 'focusout');
  p.send(first, 'change');
  assert.deepEqual(p.log.at(-1), ['RowSelect', { selectedRowIndices: [1, 2] }]);
  assert.equal(p.log.length, 3);
});

test('copy without a callback asks once and never sends hidden columns or partial results', t => {
  const calls = [];
  const clipboard = { writeText(text) { calls.push(text); return false; } };
  const p = setup(t, { onCellCopy: undefined, selectedRowIndices: [0, 1] }, clipboard);
  p.key('c', { metaKey: true });
  assert.deepEqual(calls, ['1\tAtlas\t9\n2\tNULL\tNULL']);
  const large = setup(t, { onCellCopy: undefined, rows: [[1, '', 'x'.repeat(65535)]], selectedRowIndices: [0] }, clipboard);
  large.key('c', { ctrlKey: true });
  const custom = setup(t, { selectedRowIndices: [0] }, clipboard);
  custom.key('c', { ctrlKey: true });
  assert.equal(custom.log.at(-1)[0], 'CellCopy');
  assert.equal(calls.length, 1);
});

test('row markers and column headings stop before the two scrollbar tracks', t => {
  const page = setup(t, { rows: Array.from({ length: 100 }, (_, id) => ({ id })) });
  const parent = child => page.all().find(n => n.children?.includes(child));
  page.measure(220, 200);
  page.scroll(0, 3000);
  const row = parent(page.byTitle('Select row 100'));
  assert.equal(row.props.layout.top + row.props.layout.height, 151);
  assert.equal(parent(row).props.layout.height, 151);
  const heading = page.all().find(n => n.props?.layout?.absolute && n.props.layout.height === 34 && n.props.layout.border === 'right');
  const pinned = parent(parent(heading));
  assert.equal(pinned.props.layout.top, 0);
  assert.equal(pinned.props.layout.width, 220 - 15);
  assert.equal(pinned.props.layout.occlude, true);
  const gutter = parent(row).props.layout;
  assert.equal(gutter.top, 34);
  assert.equal(page.area.children.reduce((sum, el) => sum + el.props.layout.height, 0), 3034);
  assert.equal(gutter.absolute, true);
  assert.equal(gutter.occlude, true);
  assert.equal(gutter.width, 64);
  assert.equal(parent(heading).props.layout.width, 220 - 15 - gutter.width);
  page.measure(1000, 200);
  assert.equal(pinned.props.layout.width, 1000 - 15);
  assert.equal(parent(parent(page.byTitle('Select row 100'))).props.layout.height, 166);
});

test('the fixed gutter shares the full scroll track without shifting data columns or keyboard targets', t => {
  const page = setup(t, { columns: [{ name: 'one', width: 100 }, { name: 'two', width: 100 }],
    rows: [[1, 2], [3, 4]] });
  const parent = child => page.all().find(n => n.children?.includes(child));
  page.measure(200, 90 + 34);
  const body = parent(page.area);
  const [scroller, markers] = body.children;
  assert.equal(scroller, page.area);
  assert.equal(markers.props.layout.left, 0);
  assert.equal(markers.props.layout.height, 90 - 15);
  assert.equal(markers.props.layout.backgroundRgba, page.get('Stack').props.layout.backgroundRgba);
  assert.equal(page.area.props.scrollbarTrackRgba, 0xfafafaff);
  assert.equal(page.area.props.scrollbarThumbRgba, 0xc1c1c1ff);
  const row = parent(page.cell(0, 0));
  assert.equal(row.props.layout.width, 264);
  assert.equal(row.children[0].props.layout.width, 64);
  page.send(page.cell(0, 0), 'click');
  page.key('ArrowRight');
  assert.equal(page.area.props.scrollTo.left, 64);
  page.scroll(64, 0);
  assert.equal(parent(page.byTitle('two')).props.layout.left, 100 - 64);
  page.key('ArrowLeft');
  assert.equal(page.area.props.scrollTo.left, 0);
  page.measure(264, 90 + 34);
  assert.equal(markers.props.layout.height, 90);
});

test('sortable titles reserve icon width and keep the full title on hover', t => {
  const page = setup(t, { columns: [
    { name: 'code', type: 'number', width: 72 },
    { name: 'title', type: 'text', width: 100, sortable: false },
  ] });
  const parent = child => page.all().find(n => n.children?.includes(child));
  const button = page.byTitle('code (number)');
  const header = parent(button);
  const icon = header.children[1];
  assert.equal(icon.props.layout.width, 10);
  assert.equal(page.text('↕'), undefined);
  page.send(header, 'mouseenter');
  assert.equal(parent(parent(page.text('↕'))), icon);
  assert.equal(button.props.layout.tooltip, 'code (number)');
  page.send(header, 'mouseleave');
  assert.equal(page.text('↕'), undefined);
  const fixed = parent(page.byTitle('title (text)'));
  assert.equal(fixed.events.includes('mouseenter'), false);
  assert.equal(fixed.children.length, 2);
});

test('sorting suppresses rapid repeats but recovers after 500 ms even with a frozen wall clock', t => {
  const p = setup(t);
  const button = p.byTitle('title (text)');
  let elapsed = 1000;
  t.mock.method(Date, 'now', () => 1700000000000);
  t.mock.method(performance, 'now', () => elapsed);
  p.send(button, 'click');
  elapsed += 499;
  p.send(button, 'click');
  assert.equal(p.log.length, 1);
  elapsed += 1;
  p.send(button, 'click');
  assert.equal(p.log.length, 2);
});

test('sortable headings accept Enter and a complete Space press, with one shared click guard', t => {
  const p = setup(t, { sort: { column: 'title', direction: 'asc' } });
  const button = p.byTitle('title (text)');
  const fixed = p.byTitle('link -> s.group.id');
  assert.equal(button.props.layout.tabIndex, 0);
  assert.equal(button.props.layout.role, 'button');
  assert.equal(button.props.layout.ariaLabel, 'title (text)');
  assert.equal(fixed.props.layout.tabIndex, undefined);
  assert.ok(!fixed.events.some(type => ['click', 'keydown', 'keyup'].includes(type)));
  p.send(button, 'focusin', { focusVisible: true });
  assert.ok(button.props.layout.backgroundRgba);
  p.send(button, 'keydown', { key: ' ', repeat: true });
  p.send(button, 'keyup', { key: ' ' });
  p.send(button, 'keydown', { key: 'Enter', ctrlKey: true });
  p.send(button, 'keydown', { key: 'Enter', isComposing: true });
  p.send(button, 'keydown', { key: ' ' });
  p.send(button, 'focusout');
  p.send(button, 'keyup', { key: ' ' });
  assert.equal(button.props.layout.backgroundRgba, undefined);
  assert.deepEqual(p.log, []);
  p.send(button, 'focusin', { focusVisible: true });
  p.send(button, 'keydown', { key: 'Enter' });
  p.send(button, 'click');
  assert.deepEqual(p.log, [['SortChange', { column: 'title', direction: 'desc' }]]);
});

test('tabbing to an overscan heading reveals it without resetting the vertical position', t => {
  const p = setup(t, {
    columns: Array.from({ length: 50 }, (_, i) => ({ name: 'C' + i, width: 100 })),
    rows: Array.from({ length: 50 }, () => []),
  });
  p.measure(279, 100 + 34);
  p.scroll(200, 450);
  const frame = p.get('Stack').props.layout;
  assert.equal(frame.clip, true);
  assert.ok(!frame.focusScroll);
  const heading = p.byTitle('C4');
  p.send(heading, 'focusin', { focusVisible: false });
  assert.equal(p.area.props.scrollTo, undefined);
  p.send(heading, 'focusin', { focusVisible: true });
  assert.deepEqual(p.area.props.scrollTo, { request: 1, left: 300, top: 450 });
  p.send(heading, 'keydown', { key: ' ' });
  assert.deepEqual(p.log, []);
  p.send(heading, 'keyup', { key: ' ' });
  assert.deepEqual(p.log, [['SortChange', { column: 'C4', direction: 'asc' }]]);
  p.send(heading, 'keydown', { key: ' ' });
  for (let i = 0; i < 100; ++i) {
    p.scroll(4500, 450);
    assert.equal(p.nodes.has(heading.id), false);
    p.scroll(200, 450);
    p.send(p.byTitle('C4'), 'focusin', { focusVisible: true });
    p.send(p.byTitle('C4'), 'focusout');
  }
  assert.ok(p.peak() < 250);
  assert.notEqual(p.byTitle('C4').id, heading.id);
  assert.equal(p.byTitle('C4').props.layout.backgroundRgba, undefined);
});

gcTest(import.meta.filename, 'closing a focused grid mid-keypress releases rows, headings and sort handlers', async () => {
  const refs = [];
  function mount() {
    const columns = [{ name: 'date', width: 120 }, { name: 'city', width: 140 }];
    const rows = Array.from({ length: 100 }, (_, i) => [i, 'Location ' + i]);
    const onSortChange = () => assert.fail('Space was never released');
    refs.push(new WeakRef(columns), new WeakRef(rows), new WeakRef(onSortChange));
    const p = probe(() => h(PluginDataGrid, { columns, rows, onSortChange }), 'Stack');
    try {
      const area = [...p.nodes.values()].find(n => n.kind === 'ScrollArea');
      p.send('measure', { nodeId: area.id, measurements: [
        { nodeId: area.id, width: 240, height: 96, top: 0, left: 0 },
      ] });
      const button = [...p.nodes.values()].find(n => n.props?.layout?.tooltip === 'city');
      p.send('focusin', { nodeId: button.id, focusVisible: true });
      p.send('keydown', { nodeId: button.id, key: ' ' });
    } finally {
      p.close();
    }
  }
  for (let i = 0; i < 100; ++i) mount();
  await checkReleased(refs);
});

test('editing the last visible row survives a trip back to the pinned header', t => {
  const page = setup(t, {
    columns: [{ name: 'title', width: 250 }], editable: true,
    rows: Array.from({ length: 10000 }, (_, i) => ['row ' + i]),
  });
  page.measure(220, 140);
  page.scroll(0, 300000);
  const rows = page.area.children.filter(n => n.children?.some(i => i.events?.includes('dblclick')));
  page.send(page.cell(rows.length - 1, 0), 'dblclick');
  const input = page.get('Input');
  assert.equal(input.props.value, 'row 9999');
  page.send(input, 'input', { value: '最后一行' });
  page.key('Enter');
  assert.equal(page.log.find(([name]) => name === 'CellEdit')[1].rowIndex, 9999);
  page.scroll(0, 0);
  assert.ok(!page.text('最后一行') && page.text('row 0'));
  page.scroll(0, 300000);
  assert.ok(page.text('最后一行'));
  assert.ok(page.byTitle('Select row 10000'));
  assert.equal(page.get('Input'), undefined);
});
