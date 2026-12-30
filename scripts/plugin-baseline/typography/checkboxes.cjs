// Compare to the actual browser controls at their DOM coordinates. Count
// coverage in the interior, excluding the antialiased edge of the square.
const assert = require('node:assert/strict');

function measure(bytes, { x, y, size }) {
  const rgb = (col, row) => {
    const i = ((y + row) * 1520 + x + col) * 4;
    return [bytes[i + 2], bytes[i + 1], bytes[i]];
  };
  const edge = rgb(0, size / 2);
  const fill = rgb(3, size / 2);
  const coverage = new Map();
  const center = rgb(Math.round(size * 0.4), Math.round(size * 0.65));
  for (let j = 3; j < size - 3; j++) {
    for (let i = 3; i < size - 3; i++) {
      const pixel = rgb(i, j);
      const delta = Math.max(...pixel.map((v, k) => Math.abs(v - fill[k])));
      if (delta > 2) coverage.set(j * size + i, delta);
    }
  }
  const peak = Math.max(0, ...coverage.values());
  const mask = new Set(Array.from(coverage.keys()).filter(i => coverage.get(i) >= peak / 2));
  return { edge, fill, center, peak, mask };
}

module.exports = function checkboxes(browser, native, rects) {
  assert.deepEqual(rects.map(r => r.size), [26, 28, 32, 40, 100].flatMap(size => Array(4).fill(size)));
  return rects.map(rect => {
    const a = measure(browser, rect), b = measure(native, rect);
    const common = Array.from(a.mask).filter(i => b.mask.has(i)).length;
    const overlap = common / (a.mask.size + b.mask.size - common || 1);
    const { mask: ref, ...expected } = a;
    const { mask: actual, ...observed } = b;
    return { rect, expected, observed, pixels: [ref.size, actual.size], overlap };
  });
};

module.exports.verify = function verify(controls) {
  for (const [stage, rows] of Object.entries(controls)) {
    for (const { rect, expected, observed, pixels, overlap } of rows) {
      const name = stage + ' ' + JSON.stringify(rect);
      for (const key of ['edge', 'fill', 'center']) {
        assert(expected[key].every((value, i) => Math.abs(value - observed[key][i]) <= 2),
          name + ' incorrect ' + key + ': ' + observed[key] + ' expected ' + expected[key]);
      }
      if (stage.startsWith('home-')) {
        // Each rasterizer handles half-covered pixels differently, especially at 13px.
        assert(expected.peak > 20 && Math.abs(expected.peak - observed.peak) <= 2, name);
        assert(overlap >= (rect.size === 100 ? 0.94 : 0.8), name + ' mark overlap ' + overlap);
      } else {
        assert.deepEqual(pixels, [0, 0], name + ' residual mark after unchecking');
      }
    }
  }
};
