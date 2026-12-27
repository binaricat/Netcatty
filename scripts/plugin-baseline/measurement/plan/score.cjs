const assert = require('node:assert/strict');
const widths = [720, 360];
const themes = ['light', 'dark'];
const states = ['home', 'dialog'];
// Zero retains an empty track and a 0% label. Missing cost has neither.
const percentages = {home: [100, 24, 25, 0, null], dialog: [100, 59, 60, null, null]};

function scan(image, groups) {
  const {width, height} = image.getSize();
  assert.deepEqual([width, height], [1520, 1520], 'Expected 760x760 viewport at 2x');
  const bytes = image.toBitmap(); // macOS BGRA
  const offset = (x, y) => 4 * (width * y + x);
  const red = (x, y) => bytes[offset(x, y) + 2];
  function barColor(x, y) {
    const p = offset(x, y);
    const b = bytes[p], g = bytes[p + 1], r = bytes[p + 2];
    if (r >= 254 && g <= 1 && b <= 1) return 'high';
    if (Math.abs(r - 16) <= 1 && Math.abs(g - 185) <= 1 && Math.abs(b - 129) <= 1) return 'low';
    if (r > 240 && g > 150 && g < 170 && b < 15) return 'medium';
    if (Math.abs(r - 102) <= 1 && Math.abs(g - 102) <= 1 && Math.abs(b - 102) <= 1) return 'empty';
  }

  function scanCard({rect, labels}) {
    // Use the flat background inside the right padding to locate actual rows
    // independently of the text or fill. No layout data from the GPUI host.
    const near = Math.round((rect.right - 5) * 2);
    let top = Math.round(2 * (rect.top + 10));
    let bottom = top;
    while (top > 0 && red(near, top - 1) < 240) top--;
    while (bottom < height && red(near, bottom) < 240) bottom++;
    let left = 0, right = width;
    const mid = Math.round((top + bottom) / 2);
    while (left < width && red(left, mid) >= 240) left++;
    while (right > left && red(right - 1, mid) >= 240) right--;
    const text = labels.map(({text}) => ({text, x: Infinity, y: Infinity, end: 0, bottom: 0}));
    let stray = 0;
    let bar = null;
    for (let y = top; y < bottom; y++) {
      // A contiguous run of a fill color and/or gray is one bar scanline.
      for (let x = 0; x < width; x++) {
        if (red(x, y) >= 240 && bytes[offset(x, y)] >= 240) continue;
        const color = barColor(x, y);
        if (color) {
          let end = x;
          while (end < width && barColor(end, y) === color) end++;
          let edge = end;
          while (edge < width && barColor(edge, y) === 'empty') edge++;
          if (edge - x >= 12) {
            const fill = color === 'empty' ? 0 : (end - x) / 2;
            if (!bar) bar = { x: x / 2, y: y / 2, width: (edge - x) / 2, height: 0, color, fill };
            if (bar.x !== x / 2 || bar.y + bar.height !== y / 2 || bar.width !== (edge - x) / 2 ||
                bar.color !== color || bar.fill !== fill) bar.irregular = true;
            bar.height += 0.5;
            x = edge - 1;
            continue;
          }
        }
        if (red(x, y) >= 135) continue;
        // Include at most half the 8px inter-label gap. Count unexpected
        // ink separately so missing costs can't retain stale text.
        const index = labels.findIndex(({rect: r}) => x / 2 >= r.left - 4 && x / 2 < r.right + 4 &&
          y / 2 >= r.top - 3 && y / 2 < r.bottom + 3);
        if (index < 0) { stray++; continue; }
        const box = text[index];
        box.x = Math.min(box.x, x / 2);
        box.y = Math.min(box.y, y / 2);
        box.end = Math.max(box.end, (x + 1) / 2);
        box.bottom = Math.max(box.bottom, (y + 1) / 2);
      }
    }
    return {left: left / 2, right: right / 2, top: top / 2, bottom: bottom / 2, bar, stray, labels: text.map(box => box.end ? box : null)};
  }
  return groups.map(({rows}) => rows.map(scanCard));
}

function compare(reference, observed, state, theme) {
  return widths.flatMap((width, group) => {
    assert.equal(reference[group].length, percentages[state].length);
    return reference[group].map((ref, row) => {
      const pct = percentages[state][row];
      const actual = observed[group][row];
      const errors = [];
      const delta = {barX: 0, barY: 0, fill: 0, textX: 0, textY: 0, textWidth: 0,
        cardX: Math.max(Math.abs(ref.left - actual.left), Math.abs(ref.right - actual.right)),
        cardY: Math.max(Math.abs(ref.top - actual.top), Math.abs(ref.bottom - actual.bottom))};
      for (const [side, card] of Object.entries({electron: ref, gpui: actual})) {
        if (card.stray || card.labels.some(label => !label)) errors.push(side + ' missing/unexpected text');
        if (pct === null) {
          if (card.bar) errors.push(side + ' unexpected bar');
          continue;
        }
        const color = pct === 0 ? 'empty' : pct < 25 ? 'low' : pct < 60 ? 'medium' : 'high';
        const bar = card.bar;
        if (!bar || bar.irregular || bar.color !== color || bar.width !== 54 || bar.height !== 5 ||
            Math.abs(bar.fill - 54 * pct / 100) > 0.5) errors.push(side + ' incorrect bar');
      }
      if (ref.bar && actual.bar) {
        delta.barX = Math.abs(ref.bar.x - actual.bar.x);
        delta.barY = Math.abs(ref.bar.y - actual.bar.y);
        delta.fill = Math.abs(ref.bar.fill - actual.bar.fill);
      }
      ref.labels.forEach((a, index) => {
        const b = actual.labels[index];
        if (!a || !b) return;
        delta.textX = Math.max(delta.textX, Math.abs(a.x - b.x));
        delta.textY = Math.max(delta.textY, Math.abs(a.y + a.bottom - b.y - b.bottom) / 2);
        delta.textWidth = Math.max(delta.textWidth, Math.abs((a.end - a.x) - (b.end - b.x)));
      });
      const limits = {barX: width === 360 ? 0.5 : 1, barY: 0, fill: 0.5, textX: 1,
        textY: 1, textWidth: 0.5, cardX: 0, cardY: 0.5};
      for (const [key, value] of Object.entries(delta)) {
        if (value > limits[key]) errors.push(key);
      }
      return {theme, state, width, row, pct, delta, errors, reference: ref, observed: actual};
    });
  });
}

module.exports = { widths, themes, states, scan, compare };
