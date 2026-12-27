const { test } = require('node:test');
const assert = require('node:assert/strict');
const { checkAlerts } = require('./alerts-check.cjs');

function sample({ dx = 0, dy = 0, bar = 0, clip = 0, missing = false } = {}) {
  const bytes = Buffer.alloc(1520 * 1520 * 4);
  for (let y = 245; y < 249 - clip; y++) {
    for (let x = 1337 + bar; x < 1510 + bar; x++) bytes[4 * (1520 * y + x)] = 255;
  }
  for (let i = 0; i < 16; i++) {
    if (i === 9 && missing) continue;
    const top = 750 + Math.floor(i / 4) * 200 + (i === 9 ? dy : 0);
    const left = 536 + i % 4 * 220 + (i === 9 ? dx : 0);
    for (let y = 0; y < 56; y++) {
      for (let x = 0; x < 200; x++) {
        const edge = y < 2 || y >= 54;
        if (edge ? x >= 8 && x < 192 : x < 2 || x >= 198) {
          bytes[4 * (1520 * (y + top) + x + left) + 1] = 37;
        }
      }
    }
  }
  return bytes;
}

test('the active underline cannot accumulate rounding error after several labels', () => {
  const ref = sample();
  const check = opts => checkAlerts(ref, sample(opts), 760, 'midnight', 'zh-CN', 'alerts');
  check({ bar: 1 });
  assert.throws(() => check({ bar: 3 }), /bar\[0\] left/);
  assert.throws(() => check({ clip: 1 }), /missing bar/);
});

test('one shifted or missing input fails even when all other fields match', () => {
  const ref = sample();
  const check = opts => checkAlerts(ref, sample(opts), 760, 'midnight', 'zh-CN', 'alerts');
  check({ dx: -1, dy: 1 });
  assert.throws(() => check({ dx: 2 }), /fields\[9\] left/);
  assert.throws(() => check({ dy: -2 }), /fields\[9\] top/);
  assert.throws(() => check({ missing: true }), /missing fields/);
});
