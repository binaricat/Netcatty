const assert = require('node:assert/strict');

// Measure actual ink against the Electron reference. At 760 the history panel
// leaves only 29px for the paragraph. Wide words extend into the right padding
// and are clipped by the viewport, so do not use the computed DOM width alone.
function checkWelcomeInk(ref, actual, width, frame, name) {
  const { desc } = frame.welcomeLayout;
  assert.ok(desc.lines.length);
  const stride = width * 2;
  const x0 = Math.floor(desc.x * 2);
  const x1 = Math.floor((frame.history.panel.x - 7) * 2);
  function ink(bitmap, line) {
    const green = (x, y) => bitmap[(y * stride + x) * 4 + 1];
    const bg = green(x0 - 3, Math.floor(line.y * 2));
    let left = x1, right = x0, top = Infinity, bottom = -Infinity;
    const from = Math.round((line.y - 2) * 2);
    const to = Math.round((line.y + line.height + 2) * 2);
    for (let y = from; y < to; y++) {
      for (let x = x0 - 3; x < x1; x++) {
        if (Math.abs(green(x, y) - bg) < 48) continue;
        left = Math.min(left, x);
        right = Math.max(right, x);
        top = Math.min(top, y);
        bottom = Math.max(bottom, y);
      }
    }
    assert.ok(left <= right, 'Blank line in ' + name + ': ' + line.text);
    return [left, right, top, bottom];
  }
  for (const line of desc.lines) {
    const expected = ink(ref, line);
    const found = ink(actual, line);
    const delta = found.map((v, i) => Math.abs(v - expected[i]));
    assert.ok(Math.max(...delta) <= 3,
      `Wrong line breaks or glyph positions in ${name} for "${line.text}" (edge offsets ${delta})`);
  }
}

// Card borders detect height drift even when cumulative image differences
// are small. Sample away from the corners, content and trailing dashed card.
function checkWelcomeCards(ref, actual, width, frame, name) {
  function edge(bitmap, x, y) {
    const offset = (row) => (row * width * 2 + Math.round(2 * x)) * 4;
    const center = Math.round(y * 2);
    const bg = offset(center - 14);
    for (let row = center - 12; row <= center + 12; row++) {
      const i = offset(row);
      if ([0, 1, 2].some(channel => Math.abs(bitmap[i + channel] - bitmap[bg + channel]) > 4)) return row;
    }
    assert.fail('Card edge missing at ' + [x, y] + ' in ' + name);
  }
  const { cards } = frame.welcomeLayout;
  assert.equal(cards.length, 5);
  for (const card of cards.slice(0, 4)) {
    const x = card.x + card.width / 2;
    const expected = edge(ref, x, card.y);
    const seen = edge(actual, x, card.y);
    assert.ok(Math.abs(seen - expected) <= 2,
      `Card "${card.label}" shifted in ${name} by ${seen - expected} device pixels`);
  }
}

module.exports = { checkWelcomeInk, checkWelcomeCards };
