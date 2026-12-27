const { test } = require('node:test');
const assert = require('node:assert/strict');
const { checkDashboardAction } = require('./dashboard-ink.cjs');

function strip(width, left, right) {
  const stride = width * 8;
  const offset = stride * (width === 760 ? 224 : 173);
  const bitmap = Buffer.alloc(offset + stride);
  bitmap.fill(8, offset + left * 4, offset + right * 4);
  return bitmap;
}

for (const [width, left, right] of [[760, 1167, 1435], [1100, 1903, 2172]]) {
  test('dashboard button keeps both edges at ' + width, () => {
    const reference = strip(width, left, right);
    const check = (l, r) => checkDashboardAction(reference, strip(width, l, r), width, 'fixture');
    check(left, right + 1);
    assert.throws(() => check(left - 7, right - 9), /action left/);
    assert.throws(() => check(left, right - 2), /action right/);
    assert.throws(() => check(left, left), /missing dashboard action/);
  });
}
