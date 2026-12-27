const assert = require('node:assert/strict');
const { test } = require('node:test');
const { checkToastInk } = require('./toast-ink.cjs');

// Synthetic BGRA test surfaces. Change one property at a time and never
// rewrite a reference PNG or depend on an application's installed profile.
const width = 180;
function fixture({
  dark = false,
  shift = 0,
  dx = 0,
  dy = 0,
  size = 12,
  square = false,
  color = 0x10b981,
} = {}) {
  const stride = width * 2;
  const image = Buffer.alloc(stride * 1520 * 4);
  const paint = (x, y, c) => image.writeUInt32LE(0xff000000 + c, 4 * (y * stride + x));
  const left = 68 + shift;
  for (let y = 1374; y < 1444; y++) {
    for (let x = left; x < 328; x++) {
      const border = y < 1376 || y >= 1442 || x < left + 2 || x >= 326;
      paint(x, y, border ? 0x728090 : dark ? 0x181c25 : 0xffffff);
    }
  }
  const radius = size / 2;
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      if (square || Math.hypot(x + 0.5 - radius, y + 0.5 - radius) < radius)
        paint(left + 32 + dx + x - radius, 1409 + dy + y - radius, color);
    }
  }
  // Unrelated green ink must not count as a toast.
  paint(246, 1409, 0x10b981);
  return image;
}

for (const dark of [true, false]) {
  test('records device pixel bounds and the independent frame delta, dark=' + dark, () => {
    const result = checkToastInk(fixture({ dark }), fixture({ dark, shift: -1 }), width, 'sample');
    assert.deepEqual(result.reference, { x: 100, y: 1409, diameter: 12, area: 112, color: '#10b981' });
    assert.equal(result.dx, -1);
    assert.equal(result.dy, 0);
    assert.equal(result.differentPixels, 0);
    assert.equal(result.maxChannelDelta, 0);
    assert.equal(result.actual.x, 99);
  });
}

test('reports edge antialiasing separately from the half-coverage silhouette', () => {
  const seen = fixture();
  seen.writeUInt32LE(0xff15bb84, (1409 * width * 2 + 94) * 4);
  const result = checkToastInk(fixture(), seen, width, 'edge');
  assert.equal(result.differentPixels, 1);
  assert.equal(result.maxChannelDelta, 5);
});

for (const [name, options, reason] of [
  ['missing', { size: 0 }, /color/],
  ['one RGB channel off by one', { color: 0x10b982 }, /color/],
  ['square instead of circle', { square: true }, /shape/],
  ['small', { size: 10 }, /shape/],
  ['large', { size: 14 }, /shape/],
  ['horizontal displacement inside toast', { dx: 1 }, /position/],
  ['vertical displacement inside toast', { dy: -1 }, /position/],
  ['frame displaced', { shift: 2 }, /shifted/],
]) {
  test('rejects ' + name, () => {
    assert.throws(() => checkToastInk(fixture(), fixture(options), width, name), reason);
  });
}

test('rejects missing reference paint, blank captures and truncated bitmaps', () => {
  const seen = fixture();
  assert.throws(() => checkToastInk(fixture({ size: 0 }), seen, width, 'empty'), /Electron/);
  assert.throws(
    () => checkToastInk(seen, Buffer.alloc(seen.length), width, 'blank'),
    /toast frame|misaligned/,
  );
  assert.throws(() => checkToastInk(seen, seen.subarray(1), width, 'truncated'), /size/);
});
