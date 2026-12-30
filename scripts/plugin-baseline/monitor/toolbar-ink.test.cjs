const assert = require('node:assert/strict');
const { test } = require('node:test');
const { checkToolbar } = require('./toolbar-ink.cjs');

function sample(left, right) {
  const bytes = Buffer.alloc(1520 * 1520 * 4);
  for (let y = 103; y < 159; y++) {
    for (let x = left; x < right; x++) bytes[4 * (1520 * y + x)] = 250;
  }
  return bytes;
}
test('the terminal button cannot drift with a run of color transitions', () => {
  const ref = sample(1096, 1226);
  checkToolbar(ref, sample(1095, 1226), 760, 'aligned');
  assert.throws(() => checkToolbar(ref, sample(1101, 1233), 760, 'drift'), /left edge/);
  assert.throws(() => checkToolbar(ref, sample(1096, 1228), 760, 'wider'), /right edge/);
  assert.throws(() => checkToolbar(ref, sample(0, 0), 760, 'blank'), /Missing/);
});

test('a service count is visible on the same line in both themes and widths', () => {
  const { checkCounter } = require('./toolbar-ink.cjs');
  for (const [width, y] of [[760, 300], [1100, 216]]) {
    for (const theme of ['snow', 'midnight']) {
      const bg = theme === 'snow' ? 255 : 0;
      const sample = (offset) => {
        const bitmap = Buffer.alloc(2 * width * 1520 * 4, bg);
        for (let j = y; j < y + 24; j++) {
          for (let x = 505; x < 630; x++) {
            if (x >= 600 && offset == null) continue;
            const row = x < 600 ? j : j + offset;
            bitmap[(row * width * 2 + x) * 4 + 1] = 255 - bg;
          }
        }
        return bitmap;
      };
      const ref = sample(0);
      checkCounter(ref, sample(0), width, theme, 'valid');
      for (const offset of [undefined, 17]) {
        assert.throws(() => checkCounter(ref, sample(offset), width, theme, 'invalid'), /service counter/);
      }
    }
  }
});

test('all seven widget squares must match the reference edges, including a half-pixel shift', () => {
  const { checkWidgets } = require('./toolbar-ink.cjs');
  for (const theme of ['snow', 'midnight']) {
    const frame = (dx, dy, clip = 0) => {
      const bytes = Buffer.alloc(1520 * 1520 * 4);
      for (let row = 0; row < 7; row++) {
        const top = 192 + 50 * row + (row === 2 ? dy : 0);
        for (let y = top; y < top + 26 - (row === 2 ? clip : 0); y++) {
          for (let x = 652 + dx; x < 678 + dx; x++)
            bytes.writeUInt32LE(theme === 'snow' ? 0xff0075ff : 0xff99c8ff, 4 * (y * 1520 + x));
        }
      }
      return bytes;
    };
    const check = image => checkWidgets(frame(0, 0), image, 760, theme, 'test');
    assert.equal(check(frame(0, 0)).length, 7);
    for (const args of [[1, 0], [0, 1], [0, 0, 1], [0, 0, 26]]) {
      assert.throws(() => check(frame(...args)), /shifted or clipped/);
    }
  }
});
