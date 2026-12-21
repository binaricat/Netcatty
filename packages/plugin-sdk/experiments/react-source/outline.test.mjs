import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { test } from 'node:test';
import { useState } from 'react';
import { box } from './layout.mjs';
import { indexRules } from './match.mjs';
import { buttonContentLayout, outsetStrokes } from './pseudo.mjs';
import { jsx } from './runtime.mjs';
import { compileRules } from './style.mjs';
import { probe } from './virtual-probe.mjs';

function paint(properties) {
  const style = { outline: '2px solid #f00', 'outline-offset': '-1px', ...properties };
  const layout = box(style);
  const layers = [outsetStrokes(style, layout)].flat().filter(Boolean);
  return { layout, layers: layers.map(layer => layer.props.layout) };
}

test('inset outlines cover thick borders without changing the content box or consuming a pointer target', () => {
  const size = { width: '32px', height: '32px', border: '3px solid #999', 'border-radius': '6px' };
  const { layout, layers: [border, outline] } = paint(size);
  assert.equal(layout.borderWidthPx, 3);
  assert.equal(layout.borderRgba, 0);
  assert.equal(layout.shadow, undefined);
  assert.deepEqual([border.left, border.borderWidthPx, border.borderRgba], [-3, 3, 0x999999ff]);
  assert.deepEqual([outline.left, outline.borderWidthPx, outline.radiusPx], [-4, 2, 7]);
  for (const offset of [-4, -2, -1, 0, 1, 2, 3]) {
    const out = paint({ ...size, 'outline-offset': offset + 'px' });
    const ring = out.layers.at(-1);
    assert.equal(ring.left, -(offset + 2) - 3);
    assert.equal(ring.radiusPx, 6 + offset + 2);
    assert.equal(ring.borderWidthPx, 2);
    assert.equal(ring.absolute, true);
    assert.equal(ring.borderRgba, 0xff0000ff);
  }
});

test('brightness changes outline color once and a hard displaced shadow never fills the transparent center', () => {
  const { layout, layers } = paint({ filter: 'brightness(.5)', 'box-shadow': '0 2px 0 3px #0f0' });
  assert.equal(layout.shadow, undefined);
  assert.equal(layers.at(-1).borderRgba, 0x800000ff);
  assert.equal(layers.length, 6);
  for (const band of layers.slice(0, -1)) {
    assert.equal(band.borderRgba, 0x008000ff);
    for (const side of ['top', 'right', 'bottom', 'left']) assert.ok(-band[side] >= band.borderWidthPx);
  }
  assert.equal(layers[4].top, -1);
  assert.equal(layers[4].bottom, -5);
  for (const shadow of ['0 4px 6px #333', '2px 0 0 1px #888', '1px 0 0 3px #0008']) {
    const applied = paint({ 'box-shadow': shadow });
    assert.equal(applied.layers.length, 1);
    assert.deepEqual(applied.layout.shadow, box({ 'box-shadow': shadow }).shadow);
  }
});

test('only the content clips, and repeated focus changes keep the button and its content stable', () => {
  const page = probe(() => {
    const [focused, set] = useState(false);
    return jsx('button', {
      style: {
        width: 72, height: 32, padding: '4px 6px', border: '2px solid #999', overflow: 'hidden',
        borderRadius: 6, outline: focused ? '2px solid #f00' : 'none', outlineOffset: '-1px',
      },
      children: jsx('span', { children: 'Booking' }),
      onFocus: () => set(true), onBlur: () => set(false),
    });
  }, 'Button');
  try {
    const base = page.nodes.size;
    const content = page.area.children[0].id;
    for (let i = 0; i < 100; i++) {
      page.send('focusin', { focusVisible: true });
      const children = page.area.children;
      assert.equal(children.at(-1).id, content);
      assert.equal(page.nodes.size, base + 2);
      for (const layer of children.slice(0, -1)) assert.deepEqual(layer.events, []);
      const outer = page.area.props.layout, inner = children.at(-1).props.layout;
      assert.equal(outer.clip, undefined);
      assert.equal(outer.pl, undefined);
      assert.deepEqual([inner.clip, inner.focusScroll, inner.pl, inner.pt, inner.radiusPx], [true, true, 6, 4, 4]);
      page.send('focusout');
      assert.equal(page.nodes.size, base);
      assert.equal(page.area.props.layout.clip, true);
      assert.equal(page.area.props.layout.pl, 6);
    }
  } finally {
    page.close();
  }
  const ordinary = { clip: true, pl: 6 };
  assert.deepEqual(buttonContentLayout(ordinary, undefined), { flexGrow: 1 });
  assert.deepEqual(ordinary, { clip: true, pl: 6 });
});

test('pinned V1 focus uses the keyboard rule, and selection keeps its own gap', (t) => {
  const repo = resolve(import.meta.dirname, '../../../../../netcatty-database-plugin');
  const rev = 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad';
  const sheet = spawnSync('git', ['-C', repo, 'show', rev + ':src/style.css'], { encoding: 'utf8' });
  if (sheet.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
  const diagnostics = [];
  const match = indexRules(compileRules(sheet.stdout, 'style.css', diagnostics));
  const root = match('section', 'ndb-workbench', {}, null, {
    variables: { '--ring': '0 100% 50%', '--primary': '180 100% 50%', '--input': '0 0% 50%' },
  });
  const keyboard = { focus: true, focusVisible: true };
  for (const tag of ['button', 'input', 'textarea', 'select']) {
    const attrs = tag === 'input' ? { type: 'text' } : {};
    const name = tag === 'button' ? 'ndb-icon-btn' : '';
    const normal = match(tag, name, attrs, root, { focus: true });
    const focused = match(tag, name, attrs, root, keyboard);
    assert.equal(normal.outline, undefined);
    assert.equal(focused['outline-offset'], '-1px');
    const layout = box(focused);
    assert.equal(layout.borderRgba, 0xff0000ff);
    assert.equal(layout.shadow.spread, 1);
    assert.equal(layout.shadow.colorRgba, 0xff0000ff);
  }
  const chosen = match('button', 'ndb-color-swatch ndb-swatch-blue is-chosen', {}, root, keyboard);
  const layout = box(chosen);
  const outline = outsetStrokes(chosen, layout).props.layout;
  assert.equal(outline.left, -6);
  assert.equal(outline.borderWidthPx, 2);
  assert.equal(outline.radiusPx, 14);
  assert.equal(outline.borderRgba, 0x00ffffff);
  assert.deepEqual(diagnostics.filter(d => d.feature === 'outline-offset').map(d => d.line), [109, 2135]);
});
