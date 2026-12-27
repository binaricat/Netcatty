// A page-wide difference score can hide a clipped row or a missing danger style.
// Use the actual Electron menu geometry and test both images independently.
const assert = require('node:assert/strict');

function inspect(bitmap, width, menu, name) {
  const { panel, items } = menu;
  assert.deepEqual(panel, { x: 125, y: 245, width: 220, height: 394 }, name);
  assert.equal(items.length, 12, name);
  const offset = (x, y) => 4 * (y * 2 * width + x);
  const green = (x, y) => bitmap[offset(x, y) + 1];
  const cx = 2 * panel.x + panel.width, cy = 2 * panel.y + panel.height;
  const bg = green(cx, 2 * panel.y + 5);
  const edges = [
    [2 * panel.x, cy, 1, 0], [2 * (panel.x + panel.width) - 1, cy, -1, 0],
    [cx, 2 * panel.y, 0, 1], [cx, 2 * (panel.y + panel.height) - 1, 0, -1],
  ];
  for (const [x, y, dx, dy] of edges) {
    assert(Math.abs(green(x, y) - bg) > 6 && green(x + dx * 2, y + dy * 2) === bg,
      'Missing menu edge in ' + name + ' at ' + [x, y]);
  }
  return items.map(item => {
    let left = Infinity, right = 0, top = Infinity, bottom = 0, red = 0, ink = 0;
    for (let y = 2 * item.y; y < 2 * (item.y + item.height); y++) {
      for (let x = 2 * item.x; x < 2 * (item.x + item.width); x++) {
        const i = offset(x, y);
        const g = bitmap[i + 1], r = bitmap[i + 2];
        if (Math.max(Math.abs(g - bg), Math.abs(r - bg)) < 60) continue;
        ink++;
        if (r - g > 70) red++;
        left = Math.min(left, x);
        right = Math.max(right, x);
        top = Math.min(top, y);
        bottom = Math.max(bottom, y);
      }
    }
    const message = name + ' / ' + item.label;
    assert(ink > 60 && top > 2 * item.y && bottom < 2 * (item.y + item.height) - 1,
      'Missing or clipped label: ' + message);
    assert.equal(red > ink / 2, item.danger, 'Wrong danger color: ' + message);
    return { left, right, top, bottom };
  });
}

function checkContextInk(reference, actual, width, menu, name) {
  const expected = inspect(reference, width, menu, 'Electron ' + name);
  const seen = inspect(actual, width, menu, 'GPUI ' + name);
  seen.forEach((box, i) => {
    for (const key of Object.keys(box)) {
      const delta = box[key] - expected[i][key];
      assert(Math.abs(delta) <= 2, name + ' / ' + menu.items[i].label + ' ' + key + ' offset ' + delta);
    }
  });
  return {expected, seen};
}

module.exports = { checkContextInk };
