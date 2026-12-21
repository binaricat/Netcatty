import assert from 'node:assert/strict';
import { test } from 'node:test';
import { box } from './layout.mjs';
import { project } from './projection.mjs';
import { outsetStrokes } from './pseudo.mjs';

function draw(style, parent) {
  const layout = box(style);
  const context = project(layout, style, parent);
  return { layout, context };
}

const origin = {
  position: 'absolute',
  width: '0',
  height: '0',
  left: '0',
  top: '0',
  'transform-origin': '0 0',
  transform: 'translate(-11.71px, 7.19px) scale(.8)',
};
const dial = {
  position: 'absolute',
  width: '28px',
  height: '28px',
  border: '1px solid red',
  transform: 'translate(150.3px, 76.44px) translate(-50%, -50%)',
  'border-radius': '14px',
  'box-shadow': '0 0 0 3px #33669988',
};

test('a zoomed circular control uses a concentric passive outline without moving its content', () => {
  const layer = draw(origin);
  const button = draw(dial, layer.context);
  const { layout } = button;
  const expected = { ...layout };
  delete expected.shadow;
  const outline = outsetStrokes(dial, layout);
  assert.deepEqual(layout, expected);
  const ring = outline.props.layout;
  assert.equal(ring.borderRgba, 0x33669988);
  assert.equal(ring.borderWidthPx, 3 * 0.8);
  assert.equal(ring.radiusPx, layout.width / 2 + ring.borderWidthPx);
  assert.equal(ring.left, -ring.borderWidthPx - layout.borderWidthPx);
  for (const edge of ['top', 'right', 'bottom']) assert.equal(ring[edge], ring.left);
  assert.equal(ring.absolute, true);
  assert.deepEqual(Object.keys(outline.props), ['layout']);
  const caption = draw({ position: 'absolute', left: '50%', top: '100%' }, button.context);
  assert.equal(caption.layout.left, 13 * 0.8);
  assert.equal(caption.layout.top, 26 * 0.8);
});

test('soft, displaced, clipped, negative and noncircular shadows keep the native effect and limits', () => {
  for (const change of [
    { 'box-shadow': '1px 0 0 3px #abc' },
    { 'box-shadow': '0 0 2px 3px #abc' },
    { 'box-shadow': '0 0 0 -1px #abc' },
    { 'border-radius': '5px' },
    { width: '32px' },
    { overflow: 'hidden' },
  ]) {
    const style = { ...dial, ...change };
    const { layout } = draw(style, draw(origin).context);
    assert.equal(outsetStrokes(style, layout), undefined);
    assert(layout.shadow);
  }
  const large = draw({ ...dial, 'box-shadow': '-100px 100px 45px 23px #abc', transform: 'scale(3)' });
  const { x, y, blur, spread } = large.layout.shadow;
  assert.deepEqual([x, y, blur, spread], [-128, 128, 64, 32]);
});

test('translated layers keep the exact anchor of rotated paths across zoom and display densities', () => {
  const previous = globalThis.devicePixelRatio;
  try {
    for (const dpr of [1, 1.5, 2, 3]) {
      globalThis.devicePixelRatio = dpr;
      const snap = (n) => (Math.sign(n) * Math.ceil(Math.abs(n) * dpr - 0.5)) / dpr;
      const { layout: world, context } = draw(origin);
      const layer = draw({ position: 'absolute', left: '0', top: '0', height: '0', width: '0' }, context);
      const { layout: line } = draw(
        {
          position: 'absolute',
          width: '37px',
          height: '2.5px',
          background: '#135',
          transform: 'translate(22.32px, 39.63px) rotate(-21deg)',
          'transform-origin': '0 50%',
          'margin-top': '-1.25px',
        },
        layer.context,
      );
      const [x1, y1, , , , , x2, y2] = line.polygon.points;
      const x = snap(world.left) + snap(line.left) + (x1 + x2) / 2;
      const y = snap(world.top) + snap(line.top) + snap(line.mt) + (y1 + y2) / 2;
      assert.ok(Math.abs(x - (-11.71 + 22.32 * 0.8)) < 1e-6);
      assert.ok(Math.abs(y - (7.19 + (39.63 + snap(-1.25) + 1.25) * 0.8)) < 1e-6);
    }
  } finally {
    if (previous == null) delete globalThis.devicePixelRatio;
    else globalThis.devicePixelRatio = previous;
  }
});
