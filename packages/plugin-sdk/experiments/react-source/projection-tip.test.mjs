import assert from 'node:assert/strict';
import test from 'node:test';
import { box } from './layout.mjs';
import { project } from './projection.mjs';

function draw(style, parent) {
  const layout = box({ position: 'absolute', ...style });
  return { layout, context: project(layout, style, parent?.context) };
}

// Reconstruct the device-snapped origin independently of the SDK's projection.
// GPUI snaps each layout length, then snaps the applied frame translation.
function origin(layout, ratio) {
  const snap = (value = 0) => (Math.sign(value) * Math.ceil(Math.abs(value) * ratio - 0.5)) / ratio;
  return [
    snap(layout.left) + snap(layout.ml) + snap((layout.shiftX ?? 0) * snap(layout.width)),
    snap(layout.top) + snap(layout.mt) + snap((layout.shiftY ?? 0) * snap(layout.height)),
  ];
}

function near(actual, expected) {
  assert.ok(Math.abs(actual - expected) < 1e-6, 'expected ' + expected + ', got ' + actual);
}

test('a border pointer stays on a rotating dial with fractional offsets, odd lengths and zoom', () => {
  const prior = globalThis.devicePixelRatio;
  try {
    for (const ratio of [1, 1.5, 2, 3]) {
      globalThis.devicePixelRatio = ratio;
      const grid = (n) => Math.round(n * ratio) / ratio;
      for (const zoom of [0.75, 1, 1.04, 1.8]) {
        const face = draw({
          left: '0',
          top: '0',
          width: '0',
          height: '0',
          transform: 'translate(12.16px, -9.13px) scale(' + zoom + ')',
          'transform-origin': '0 0',
        });
        for (const degrees of [-127, -90, 30, 103]) {
          const hand = draw(
            {
              left: '0',
              top: '0',
              width: '43.37px',
              height: '2.5px',
              background: '#123',
              'margin-top': '-1.25px',
              'transform-origin': '0 50%',
              transform: 'translate(14.28px, 12.86px) rotate(' + degrees + 'deg)',
            },
            face,
          );
          const pointer = draw(
            {
              right: '-4px',
              top: '50%',
              width: '0',
              height: '0',
              'border-left': '6px solid #456',
              'border-top': '3.5px solid transparent',
              'border-bottom': '3.5px solid transparent',
              transform: 'translateY(-50%)',
            },
            hand,
          );
          const { points } = pointer.layout.polygon;
          assert.equal(points.length, 6);
          const theta = (degrees * Math.PI) / 180;
          const x = grid(43.37 + 4 - 6) + 6;
          const y = grid(1.25) - 1.25;
          const positions = [face, hand, pointer].map((el) => origin(el.layout, ratio));
          const [dx, dy] = positions.reduce(([a, b], [c, d]) => [a + c, b + d]);
          near(dx + points[2], 12.16 + zoom * (14.28 + x * Math.cos(theta) - y * Math.sin(theta)));
          near(
            dy + points[3],
            -9.13 + zoom * (12.86 + grid(-1.25) + 1.25 + x * Math.sin(theta) + y * Math.cos(theta)),
          );
        }
      }
    }
  } finally {
    if (prior === undefined) delete globalThis.devicePixelRatio;
    else globalThis.devicePixelRatio = prior;
  }
});

test('rounded bars retain their area within eight vertices, square corners stay unchanged', () => {
  for (const [w, h] of [
    [33, 2.5],
    [2, 18],
    [12, 12],
  ]) {
    for (const radius of [0, 0.25, 4, 999]) {
      const { layout } = draw({
        width: w + 'px',
        height: h + 'px',
        background: '#369',
        'border-radius': radius + 'px',
        transform: 'rotate(-61deg)',
      });
      const p = layout.polygon.points;
      assert.equal(p.length, radius ? 16 : 8);
      let twiceArea = 0;
      for (let i = 0; i < p.length; i += 2) {
        const j = (i + 2) % p.length;
        twiceArea += p[i] * p[j + 1] - p[i + 1] * p[j];
      }
      near(twiceArea / 2, w * h - (4 - Math.PI) * Math.min(w / 2, h / 2, radius) ** 2);
    }
  }
});
