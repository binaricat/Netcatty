const test = require('node:test');
const assert = require('node:assert/strict');
const { measure, failures } = require('./picker-compare.cjs');

// Logical coordinates, 2x pixels. Fixed patterns deliberately avoid real artwork.
const tile = { x: 600, y: 220, width: 116, height: 68 };
const image = { x: 645, y: 232, width: 26, height: 26 };

function sample({ icon = 'blue', dy = 0, lines = 1, taller = 0 } = {}) {
  const stride = 760 * 2 * 4;
  const data = Buffer.alloc(1520 * stride, 255);
  const rect = (x, y, w, h, color) => {
    for (let row = y * 2; row < (y + h) * 2; row++)
      for (let col = x * 2; col < (x + w) * 2; col++)
        data.writeUInt32LE(color, row * stride + col * 4);
  };
  rect(tile.x, tile.y, tile.width, tile.height + taller, 0xffedf0f4);
  if (icon) rect(image.x + 2, image.y + dy, 20, 22, icon === 'blue' ? 0xff2277dd : icon === 'faded' ? 0xff5999e5 : 0xffff0000);
  for (let line = 0; line < lines; line++) rect(641, 264 + line * 13, 34, 8, 0xff101820);
  return { data, stride };
}

const reference = sample();
const detect = options => failures(measure(reference, sample(options), { tile, image }));

test('accepts a half pixel rounding difference', () => {
  assert.deepEqual(detect({ dy: 0.5 }), []);
});

test('rejects missing artwork even if a caption still paints', () => {
  assert.ok(detect({ icon: null }).includes('ink'));
});

test('rejects a different icon with identical footprint', () => {
  assert.ok(detect({ icon: 'red' }).includes('artwork'));
});

test('rejects a blank label with intact art', () => {
  assert.ok(detect({ lines: 0 }).includes('caption'));
});

test('reports a wrapped label and shifted adjacent art separately', () => {
  const wrapped = detect({ taller: 13, lines: 2 });
  assert.ok(wrapped.includes('layout') && wrapped.includes('wrap'));
  const shifted = detect({ taller: 13, dy: 6.5 });
  assert.ok(shifted.includes('offset') && !shifted.includes('artwork'));
});

test('rejects thin-line contrast loss even with unchanged ink area', () => {
  assert.deepEqual(detect({ icon: 'faded' }), ['artwork']);
});
