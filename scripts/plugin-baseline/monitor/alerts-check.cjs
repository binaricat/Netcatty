const assert = require('node:assert/strict');

// Track the painted tab after the auto-sized labels. Rounding each individual
// label to CSS pixels shifts this marker despite the glyphs looking correct.
// The fleet fixture also has a 2x grid of 28px-high threshold fields.
function measureAlerts(bitmap, width, theme, name) {
  const stride = width * 2;
  assert.equal(bitmap.length, stride * 1520 * 4, name);
  const bar = [], fields = [];
  const border = (x, y) => {
    const g = bitmap[4 * (stride * y + x) + 1];
    return theme === 'snow' ? g === 219 || g === 220 : g === 37;
  };
  const accent = (x, y) => {
    const i = 4 * (stride * y + x);
    return bitmap[i] - bitmap[i + 2] > 120;
  };
  function spans(y, match, min, visit) {
    let left;
    for (let x = 450; x <= stride; x++) {
      if (x < stride && match(x, y)) {
        left ??= x;
      } else if (left !== undefined) {
        if (x - left >= min) visit(left, x);
        left = undefined;
      }
    }
  }
  const start = width === 760 ? 218 : 150;
  for (let y = start; y < start + 40; y++) {
    spans(y, accent, 60, (left, right) => bar.push({ left, right, y }));
  }
  for (let top = 640; top < 1450; top++) {
    spans(top, border, 140, (a, b) => {
      const x = Math.floor((a + b) / 2);
      if (border(x, top - 1) || !border(x, top + 1)
        || !border(x, top + 54) || !border(x, top + 55) || border(x, top + 56)) return;
      // Find both straight sides below the rounded corners.
      let left = a - 16, right = b + 16;
      while (left <= a && !border(left, top + 28)) left++;
      while (right >= b && !border(right - 1, top + 28)) right--;
      if (left <= a && right >= b) fields.push({ left, right, top });
    });
  }
  // Adjacent boxes can differ by a physical pixel in height placement.
  for (let i = 0; i < fields.length;) {
    let end = i + 1;
    while (end < fields.length && fields[end].top - fields[i].top < 28) end++;
    const row = fields.slice(i, end).sort((a, b) => a.left - b.left);
    fields.splice(i, row.length, ...row);
    i = end;
  }
  return { bar, fields };
}

function checkAlerts(reference, actual, width, theme, locale, name) {
  const expected = measureAlerts(reference, width, theme, name);
  const seen = measureAlerts(actual, width, theme, name);
  // On the narrow English frame the active tab is beyond the viewport.
  const offscreen = locale === 'en' && width === 760;
  assert.equal(expected.bar.length, offscreen ? 0 : 4, name + ' reference tab');
  assert.equal(expected.fields.length, width === 760 ? 16 : 19, name + ' reference inputs');
  for (const key of ['bar', 'fields']) {
    assert.equal(seen[key].length, expected[key].length, name + ' clipped or missing ' + key);
    expected[key].forEach((box, i) => {
      for (const [edge, target] of Object.entries(box)) {
        const value = seen[key][i][edge];
        // Fractional line heights currently accumulate to one CSS pixel
        // vertically in the last row of the narrow English form.
        const tolerance = edge === 'top' && offscreen && i >= 12 ? 2 : 1;
        assert(Math.abs(value - target) <= tolerance,
          name + ' ' + key + '[' + i + '] ' + edge + ' at ' + value + ', expected ' + target);
      }
    });
  }
}

module.exports = { checkAlerts, measureAlerts };
