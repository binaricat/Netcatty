import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { test } from 'node:test';
import { useState } from 'react';
import { jsx } from './runtime.mjs';
import { compileRules } from './style.mjs';
import { indexRules } from './match.mjs';
import { tableFlow } from './table-flow.mjs';
import { probe } from './virtual-probe.mjs';

const el = (tag, children, attrs = {}, key) => jsx(tag, { ...attrs, children }, key);
const metric = (width, style = {}) => el('div', [
  el('span', 'AB', { style: { padding: '1px 4px' } }, 'a'),
  el('span', null, { style: { width, height: 4 } }, 'b'),
  el('span', 'C', {}, 'c'),
], { style: { display: 'flex', gap: 4, fontFamily: 'JetBrains Mono,monospace', fontSize: 10, ...style } });

test('a nested solid strip contributes a shared minimum without measuring or replacing cells', () => {
  const page = probe(() => {
    const [large, resize] = useState(true);
    return el('table', [
      el('tr', [el('th', 'Route', {}, 'a'), el('th', 'Trips', {}, 'b')], {}, 'head'),
      el('tr', [
        el('td', 'A', { onClick: () => resize(!large) }, 'name'),
        el('td', metric(large ? 85 : 32), { style: { padding: '0 5px' } }, 'chart'),
      ], {}, 'first'),
      el('tr', [el('td', 'B', {}, 'a'), el('td', metric(60), {}, 'b')], {}, 'last'),
    ]);
  }, 'Stack');
  try {
    const original = [...page.nodes.keys()];
    for (let step = 0; step < 100; step++) {
      for (const row of page.area.children) {
        assert.equal(row.children[1].props.layout.minWidth, step % 2 ? 94 : 129);
        assert.equal(row.children[0].props.layout.minWidth, 0);
      }
      assert.deepEqual([...page.nodes.keys()], original);
      assert(![...page.nodes.values()].some(n => n.events?.includes('measure')));
      page.send('click', { nodeId: page.cells()[0].id });
    }
  } finally {
    page.close();
  }
});

test('pinned V1 type distribution keeps the label, fixed bar and percentage on one line', t => {
  const repo = resolve(import.meta.dirname, '../../../../../netcatty-database-plugin');
  const rev = 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad';
  const sheet = spawnSync('git', ['-C', repo, 'show', rev + ':src/style.css'], { encoding: 'utf8' });
  if (sheet.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
  const match = indexRules(compileRules(sheet.stdout, 'style.css'));
  const root = match('div', 'ndb-workbench', {}, null, { variables: { '--font-mono': '"JetBrains Mono",monospace' } });
  const table = match('table', 'ndb-table', {}, root);
  const meter = el('div', [
    el('span', 'string', { className: 'ndb-type-chip ndb-mono' }),
    el('span', el('span', null, { className: 'ndb-schema-bar-fill', style: { width: '100%' } }),
      { className: 'ndb-schema-bar' }),
    el('span', '100%', { className: 'ndb-mono ndb-muted' }),
  ], { className: 'ndb-schema-type-row' });
  const line = el('tr', [el('td', 'score'), el('td', el('div', [meter], { className: 'ndb-schema-types' }))]);
  const rows = tableFlow('table', line, {}, undefined, table, match).children;
  assert.equal(rows[0].props.attrs.children[1].props.tableTrack.minWidth, 195);
});

test('explicit tracks, spans and unresolved box widths keep the ordinary plan', () => {
  const match = indexRules([]);
  const table = match('table');
  function plan(strip, attrs = {}, style = table) {
    const row = el('tr', [el('td', 'A'), el('td', strip, attrs)]);
    return tableFlow('table', row, {}, undefined, style, match).children[0].props.attrs.children[1].props.tableTrack;
  }
  for (const strip of [
    metric('40%'), metric(40, { flexWrap: 'wrap' }), metric(40, { minWidth: '20%' }),
    metric(40, { fontFamily: 'system-ui' }), metric(65536), metric(40, { position: 'absolute' }),
    metric(40, { display: 'none' }), metric(40, { overflow: 'hidden' }),
  ]) assert.deepEqual(plan(strip), { width: '50%', minWidth: 0, flexShrink: 0 });
  assert.equal(plan(metric(100), { width: 20 }).width, 20);
  assert.equal(plan(metric(100), { colSpan: 2 }).width, '66.667%');
  assert.equal(plan(metric(100), {}, { 'table-layout': 'fixed' }).width, '50%');
  const stripe = el('span', null, { style: { width: 24 } });
  const overBudget = el('div', Array(513).fill(stripe), { style: { display: 'flex' } });
  assert.equal(plan(overBudget).width, '50%');
});

test('measured automatic columns grow proportionally and only shrink through their wrap range', () => {
  const match = indexRules([]);
  const table = match('table', '', { style: { fontSize: 10, fontFamily: 'JetBrains Mono,monospace' } });
  const row = el('tr', [el('td', 'AA BBB'), el('td', 'AA BBB CCC'), el('td', metric(26))]);
  const [a,b,c] = tableFlow('table', row, {}, undefined, table, match).children[0].props.attrs.children
    .map(item => item.props.tableTrack);
  assert.deepEqual([a.width, b.width, c.width], [36, 60, 60]);
  assert.deepEqual([a.minWidth, b.minWidth, c.minWidth], [18, 18, 60]);
  assert.equal(a.flexGrow / b.flexGrow, 36 / 60);
  assert.equal(c.flexGrow, b.flexGrow);
  assert.equal(c.flexShrink, 0);
  assert(Math.abs(a.width * a.flexShrink / (b.width * b.flexShrink) - 18 / 42) < .0001);
});

test('table cells center a group beside wrapped text and respect the authored alignment', () => {
  for (const align of [undefined, 'middle', 'bottom', 'top']) {
    const cell = tableFlow('td', metric(40), {}, { width: 130 }, { 'vertical-align': align });
    assert.equal(cell?.flow.justify, align === 'bottom' ? 'end' : align === 'top' ? 'start' : 'center');
  }
  for (const style of [{ display: 'flex' }, { display: 'grid' }, { 'vertical-align': 'baseline' }])
    assert.equal(tableFlow('td', metric(40), {}, { width: 130 }, style), undefined);
});

test('partial measurements preserve hard minima and duplicating a row cannot change column shares', () => {
  const match = indexRules([]);
  const table = match('table');
  const text = { style: { fontSize: 10, fontFamily: 'JetBrains Mono,monospace' } };
  const heading = el('tr', [el('th', 'Gate'), el('th', 'Flight'), el('th', 'Delay')]);
  const row = el('tr', [el('td', '12', text), el('td', 'ABCDEF', text), el('td', metric(40))]);
  const project = n => tableFlow('table', [heading, ...Array(n).fill(row)], {}, undefined, table, match)
    .children[0].props.attrs.children.map(c => c.props.tableTrack);
  const one = project(1);
  assert.deepEqual(one, project(12));
  assert.deepEqual(one.map(track => track.minWidth), [12, 36, 74]);
  assert.deepEqual(one.map(track => track.flexGrow), [18, 36, 74]);
  assert(one.every(track => track.width >= track.minWidth));
});
