import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { test } from 'node:test';
import { useState } from 'react';
import { box } from './layout.mjs';
import { indexRules } from './match.mjs';
import { mixedGrid } from './mixed-grid.mjs';
import { jsx } from './runtime.mjs';
import { compileRules } from './style.mjs';
import { probe } from './virtual-probe.mjs';

const fieldStyle = {
  width: '100%', minWidth: 0, fontFamily: 'JetBrains Mono,monospace',
  fontSize: 12, padding: '5px 10px', border: '1px solid #888',
};

test('a narrowing booking row caps the smaller input before assigning the remaining width', () => {
  const page = probe(() => {
    const [equal, set] = useState(false);
    const field = (size, key) => jsx('input', { type: 'text', size, style: fieldStyle }, key);
    return jsx('section', {
      style: { display: 'grid', gridTemplateColumns: '1fr auto auto 28px', gap: 6 },
      children: [
        jsx('span', { children: 'Time' }, 'label'), field(6, 'from'), field(equal ? 6 : 10, 'to'),
        jsx('button', { onClick: () => set(!equal), children: '+' }, 'toggle'),
      ],
    });
  }, 'Stack');
  try {
    const group = page.area.children[1];
    const fields = group.children.map(cell => cell.children[0].id);
    const peak = page.peak();
    for (let i = 0; i < 100; i++) {
      const right = i % 2 ? 70 : 99;
      assert.equal(page.area.children[1], group);
      assert.deepEqual(group.props.layout, { width: 70 + right + 6, minWidth: 6, flexShrink: 1 });
      assert.equal(group.props.gap, 6);
      assert.deepEqual(group.children.map(cell => cell.props.layout), [
        { flex: 1, minWidth: 0, maxWidth: 70 }, { flex: 1, minWidth: 0, maxWidth: right },
      ]);
      assert.deepEqual(group.children.map(cell => cell.children[0].id), fields);
      assert.equal(page.peak(), peak);
      page.send('click', { nodeId: page.cells().find(n => n.kind === 'Button').id });
    }
  } finally {
    page.close();
  }
});

test('nonadjacent, unmeasured, nonzero minimum and over-budget inputs keep the individual cell path', () => {
  const cell = (size, override = {}) => ({ props: {
    tag: 'input', attrs: { size }, computed: {
      width: '100%', 'min-width': '0px', 'font-size': '12px', 'font-family': 'monospace', ...override,
    },
  } });
  const stack = (props, children) => ({ props, children });
  for (const [template, children] of [
    ['auto 1fr auto', [cell(6), {}, cell(10)]],
    ['1fr auto auto', [{}, {}, cell(10)]],
    ['1fr auto auto', [{}, cell(6, { 'min-width': '40px' }), cell(10)]],
    ['1fr auto auto', [{}, cell(6, { 'margin-left': '4px' }), cell(10)]],
    ['1fr auto auto', [{}, cell(1e7), cell(1e7)]],
  ]) {
    const row = mixedGrid({ 'grid-template-columns': template }, {}, children, stack);
    assert.equal(row.content.length, 3);
  }
  const many = Array.from({ length: 1800 }, (_, i) => i % 3 ? cell(6 + i % 3) : {});
  const full = mixedGrid({ 'grid-template-columns': '1fr auto auto' }, {}, many.slice(0, 1740), stack);
  assert.equal(full.content[0].children.length, 3);
  const normal = mixedGrid({ 'grid-template-columns': '1fr auto auto' }, {}, many.slice(0, 9), stack);
  assert.equal(normal.content[0].children.length, 2);
  assert.deepEqual(normal.content[0].children[1].props, normal.content[1].children[1].props);
});

test('inline-block computes to block for flex and grid items after the cascade, not in ordinary flow', () => {
  const diagnostics = [];
  const match = indexRules(compileRules(`
    .flag {display:inline-block; width:80px; height:5px; overflow:hidden}
    .flag.gone {display:none}
    .basket {display:grid;grid-template-columns:auto auto 1fr}
  `, 'cards.css', diagnostics));
  for (const display of ['flex', 'inline-flex', 'grid', 'block', 'none']) {
    const parent = match('section', '', { style: { display } });
    const flag = match('span', 'flag', {}, parent);
    assert.equal(flag.display, ['block', 'none'].includes(display) ? 'inline-block' : 'block');
    assert.equal(match('span', 'flag gone', {}, parent).display, 'none');
    assert.equal(match('span', 'flag', { style: { position: 'absolute' } }, parent).display, 'block');
  }
  assert.deepEqual(diagnostics.map(d => d.feature), ['display', 'grid-template-columns']);
});

test('pinned V1 meter boxes follow the actual flex parent while unknown class use stays diagnostic', (t) => {
  const repo = resolve(import.meta.dirname, '../../../../../netcatty-database-plugin');
  const rev = 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad';
  const sheet = spawnSync('git', ['-C', repo, 'show', rev + ':src/style.css'], { encoding: 'utf8' });
  if (sheet.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
  const diagnostics = [];
  const match = indexRules(compileRules(sheet.stdout, 'style.css', diagnostics));
  for (const [row, name, width] of [
    ['ndb-explain-cost-wrap', 'ndb-explain-cost-bar', 54],
    ['ndb-schema-type-row', 'ndb-schema-bar', 80],
  ]) {
    const meter = match('span', name, {}, match('div', row));
    assert.equal(meter.display, 'block');
    assert.equal(box(meter).width, width);
    assert.equal(box(meter).height, 5);
    assert.equal(box(meter).clip, true);
    assert.equal(match('span', name, {}, match('div')).display, 'inline-block');
  }
  assert.deepEqual(diagnostics.filter(d => ['display', 'grid-template-columns'].includes(d.feature))
    .map(d => d.line), [2289, 2632, 2767]);
});
