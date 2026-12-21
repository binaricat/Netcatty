import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import test from 'node:test';
import { box } from './layout.mjs';
import { indexRules } from './match.mjs';
import { project } from './projection.mjs';
import { compileRules } from './style.mjs';
import { themeVariables } from './styles-values.mjs';

function draw(style, parent) {
  const layout = box(style);
  const context = project(layout, style, parent?.context);
  return { layout, context };
}

const base = { position: 'absolute', width: '0', height: '0' };

test('a uniform transparent border accepts a single opaque side after the cascade', () => {
  const match = indexRules(compileRules(`
    .pin { width:0; height:0; border:10px solid transparent; color:#eb4570 }
    .pin.left { border-left-color:#4866ff }
    .pin.left:hover { border-left-color:currentColor }
    .pin.right { border-right:4px solid #123 }
    .pin.reset { border-left-color:red; border:4px solid transparent }
    .pin.split { border-top-color:#234; border-bottom-color:#456 }
    .pin.off { border:10px solid #abc; border-color:transparent; border-top-color:#112233 }
    .pin.square { border:2px solid #456 }
    .pin.plate { border-left-color:#4866ff; background:#fff }
    .pin.round { border-left-color:#4866ff; border-radius:10px }
  `, 'weather.css'));
  const shape = (name, hover = false) => draw(match('span', 'pin ' + name, {}, undefined, { hover })).layout;
  assert.deepEqual(shape('left').polygon, { colorRgba: 0x4866ffff, points: [0, 0, 10, 10, 0, 20] });
  assert.equal(shape('left', true).polygon.colorRgba, 0xeb4570ff);
  assert.deepEqual(shape('right').polygon.points, [14, 0, 10, 10, 14, 20]);
  assert.deepEqual(shape('off').polygon.points, [0, 0, 10, 10, 20, 0]);
  for (const name of ['reset', 'split', 'square', 'plate', 'round'])
    assert.equal(shape(name).polygon, undefined);
});

test('positive border widths snap down to whole device pixels before zoom, with one pixel minimum', () => {
  const prior = globalThis.devicePixelRatio;
  try {
    for (const ratio of [1, 1.5, 2, 3]) {
      globalThis.devicePixelRatio = ratio;
      const indicator = draw({ ...base, transform: 'scale(2)' });
      const { layout } = draw({ ...base,
        'border-left': '12.9px solid #456',
        'border-top': '8.75px solid transparent',
        'border-bottom': '0.1px solid transparent',
      }, indicator);
      const w = Math.floor(12.9 * ratio) / ratio, h = Math.floor(8.75 * ratio) / ratio;
      assert.equal(layout.width, w * 2);
      assert.equal(layout.height, (h + 1 / ratio) * 2);
      const tip = draw({ ...base,
        'border-left': '6px solid #008844',
        'border-top': '3.5px solid transparent',
        'border-bottom': '3.5px solid transparent',
      });
      assert.equal(tip.layout.height, 2 * Math.floor(3.5 * ratio) / ratio);
    }
  } finally {
    if (prior === undefined) delete globalThis.devicePixelRatio;
    else globalThis.devicePixelRatio = prior;
  }
});

test('a fractional dial hand and end marker stay aligned when rotating through zero', () => {
  const face = draw({ ...base, transform: 'translate(20.13px, 24.18px) scale(0.76)', 'transform-origin': '0 0' });
  const style = {
    position: 'absolute', width: '42.35px', height: '1.5px', 'margin-top': '-0.75px',
    'transform-origin': '0 50%', background: '#008844',
  };
  function sample(a) {
    const hand = draw({ ...style, transform: 'translate(1.02px,1.36px) rotate(' + a + 'deg)' }, face);
    const marker = draw({ ...base, right: '-4px', top: '50%', transform: 'translateY(-50%)',
      'border-top': '3.5px solid transparent', 'border-bottom': '3.5px solid transparent',
      'border-left': '6px solid #008844' }, hand);
    return [hand, marker].map(({layout}) => {
      const snap = x => Math.sign(x) * Math.ceil(Math.abs(x) * 2 - 0.5) / 2;
      const x = snap(layout.left);
      const y = snap(layout.top) + snap(layout.mt ?? 0) + snap((layout.shiftY ?? 0) * snap(layout.height));
      return layout.polygon.points.map((v, i) => (i % 2 ? y : x) + v);
    }).flat();
  }
  const horizontal = sample(0);
  for (const angle of [-0.0001, 0.0001, 360]) {
    const turned = sample(angle);
    for (const [i, x] of horizontal.entries()) assert.ok(Math.abs(x - turned[i]) < 0.0001);
  }
  const plain = draw({ ...style, transform: 'translate(1.02px,1.36px)' }, face);
  assert.equal(plain.layout.polygon, undefined);
});

test('V1 horizontal edges and their highlighted tips preserve their authored ink through zoom', (t) => {
  const repo = resolve(import.meta.dirname, '../../../../../netcatty-database-plugin');
  const file = spawnSync('git',
    ['-C', repo, 'show', 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad:src/style.css'],
    { encoding: 'utf8' });
  if (file.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
  const diagnostics = [];
  const match = indexRules(compileRules(file.stdout, 'style.css', diagnostics));
  for (const theme of ['light', 'dark']) {
    const root = match('div', 'ndb-workbench', {}, null, { variables: themeVariables(theme) });
    const stage = match('div', 'ndb-graph-canvas-stage', {}, root);
    const world = match('div', 'ndb-graph-world', { style: { transform: 'translate(20.13px,24.18px) scale(.76)' } }, stage);
    const edges = match('div', 'ndb-graph-edges-layer', {}, world);
    const face = draw(edges, draw(world));
    for (const active of [false, true]) {
      const line = match('div', 'ndb-graph-edge-line' + (active ? ' is-highlighted' : ''), {
        style: { width: '42.35px', transform: 'translate(1.02px,1.36px) rotate(0deg)' },
      }, edges);
      const hand = draw(line, face);
      const marker = draw(match('span', 'ndb-graph-edge-arrow', {}, line), hand);
      const ink = hand.layout.polygon.colorRgba;
      assert.equal(marker.layout.polygon.colorRgba, ink);
      assert.equal(marker.layout.width, 6 * .76);
      assert.equal(marker.layout.height, 7 * .76);
      if (active) assert.equal(ink, theme === 'dark' ? 0x38bdffff : 0x0088ffff);
    }
  }
  // The supported triangle is only one possible use of a multi-sided border.
  assert.ok(diagnostics.some(({ feature }) => feature === 'border-left'));
});
