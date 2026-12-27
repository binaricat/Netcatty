// In the fixed fleet fixture the final toolbar button follows four
// auto-sized controls on the narrow second line. Compare both painted
// edges, independent of the glyphs, so accumulated rounding is visible.
const assert = require('node:assert/strict');

function buttonBounds(bitmap, width, name) {
  const stride = width * 2;
  assert.equal(bitmap.length, stride * 1520 * 4);
  const runs = [];
  let start = -1;
  for (let x = 450; x <= stride; x++) {
    let blue = 0;
    if (x < stride) {
      for (let y = 0; y < 172; y++) {
        const i = 4 * (stride * y + x);
        if (bitmap[i] - bitmap[i + 2] > 140) blue++;
      }
    }
    if (blue > 20) {
      if (start < 0) start = x;
    } else if (start >= 0) {
      if (x - start > 60) runs.push({ left: start, right: x });
      start = -1;
    }
  }
  assert.equal(runs.length, 1, 'Missing or ambiguous terminal button in ' + name);
  return runs[0];
}

function checkToolbar(reference, actual, width, name) {
  const expected = buttonBounds(reference, width, name);
  const seen = buttonBounds(actual, width, name);
  for (const edge of ['left', 'right']) {
    assert(Math.abs(expected[edge] - seen[edge]) <= 1,
      name + ' toolbar ' + edge + ' edge at ' + seen[edge] + ', expected ' + expected[edge]);
  }
  return { expected, seen };
}
// The service-count suffix in the Chinese fleet must share the caption's
// baseline. A width rounded down can wrap it below the 24px button.
function checkCounter(reference, actual, width, theme, name) {
  const y0 = width === 760 ? 270 : 190;
  function measure(bitmap) {
    const rows = [];
    let suffix = 0;
    for (let y = y0; y < y0 + 78; y++) {
      let count = 0;
      for (let x = 500; x < 645; x++) {
        const green = bitmap[(y * width * 2 + x) * 4 + 1];
        if (theme === 'snow' ? green < 140 : green > 140) {
          if (x >= 600) suffix++;
          count++;
        }
      }
      if (count) rows.push(y);
    }
    assert(rows.length >= 18 && rows.length <= 28 && suffix > 40,
      'Missing or wrapped service counter in ' + name);
    return [rows[0], rows.at(-1)];
  }
  const expected = measure(reference);
  const seen = measure(actual);
  assert(seen.every((y, i) => Math.abs(expected[i] - y) <= 1), 'Displaced caption in ' + name);
}

// The isolated widget menu contains seven checked 13px squares at 2x.
// Use the repeated fill to locate the column, then measure every edge.
// A single displaced row can be lost in the average for a whole screenshot.
function checkWidgets(reference, actual, width, theme, name) {
  const stride = width * 2;
  const fill = theme === 'snow' ? 0x0075ff : 0x99c8ff;
  function measure(bitmap) {
    const accent = (x, y) => {
      const i = (stride * y + x) * 4;
      return (bitmap[i] | bitmap[i + 1] << 8 | bitmap[i + 2] << 16) === fill;
    };
    const column = new Uint16Array(stride);
    for (let y = 90; y < 530; y++) {
      for (let x = 0; x < stride; x++) if (accent(x, y)) column[x]++;
    }
    const mid = column.indexOf(Math.max(...column));
    assert(column[mid] > 120, name + ' missing checked column');
    const rows = [];
    let row;
    for (let y = 90; y < 530; y++) {
      let left = stride, right = 0;
      for (let x = Math.max(0, mid - 28); x < Math.min(stride, mid + 29); x++) {
        if (accent(x, y)) {
          left = Math.min(left, x);
          right = x + 1;
        }
      }
      if (!right) {
        row = undefined;
      } else {
        if (!row) {
          row = { left, top: y, right };
          rows.push(row);
        }
        row.left = Math.min(row.left, left);
        row.right = Math.max(row.right, right);
        row.bottom = y + 1;
      }
    }
    return rows.filter(r => r.bottom - r.top >= 18);
  }
  const boxes = measure(reference);
  assert.equal(boxes.length, 7, name);
  assert(boxes.every(r => r.right - r.left === 26 && r.bottom - r.top === 26), name);
  assert.deepEqual(measure(actual), boxes, name + ' shifted or clipped widget');
  return boxes;
}

module.exports = { checkToolbar, checkCounter, checkWidgets };
