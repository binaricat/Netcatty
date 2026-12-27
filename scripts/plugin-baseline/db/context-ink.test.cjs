const {test} = require('node:test');
const assert = require('node:assert/strict');
const {checkContextInk} = require('./context-ink.cjs');

const width = 760;
const panel = {x: 125, y: 245, width: 220, height: 394};
const items = Array.from({length: 12}, (_, i) => ({
  x: 130, y: 250 + 29 * i + 9 * [4, 7, 9, 11].filter(start => start <= i).length,
  width: 210, height: 29, label: 'row-' + i, danger: i === 9 || i === 10,
}));

function fixture(change = {}) {
  const pixels = Buffer.alloc(1520 * width * 8);
  function fill(x, y, w, h, color) {
    for (let dy = 0; dy < 2 * h; dy++) {
      const start = ((2 * y + dy) * width * 2 + 2 * x) * 4;
      for (let dx = 0; dx < 2 * w; dx++) pixels.writeUInt32LE(color, start + dx * 4);
    }
  }
  fill(panel.x, panel.y, panel.width, panel.height, 0xababab);
  fill(panel.x + 1, panel.y + 1, panel.width - (change.edge ? 1 : 2), panel.height - 2, 0xffffff);
  items.forEach((item, i) => {
    if (change.omit === i) return;
    fill(item.x + 10, item.y + 8, change.trim === i ? 18 : 24, 12,
      item.danger && !change.recolor ? 0xff0000 : 0x242424);
  });
  return pixels;
}

test('check all menu rows, text bounds, danger colors and edges independently of the editor', () => {
  const expected = fixture();
  const check = img => checkContextInk(expected, img, width, {panel, items}, 'fixture');
  assert.equal(check(fixture()).seen.length, 12);
  assert.throws(() => check(fixture({omit: 11})), /clipped label/);
  assert.throws(() => check(fixture({recolor: true})), /danger color/);
  assert.throws(() => check(fixture({trim: 3})), /right offset/);
  assert.throws(() => check(fixture({edge: true})), /Missing menu edge/);
});
