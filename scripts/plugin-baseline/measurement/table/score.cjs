const assert = require('node:assert/strict');
const themes = ['light', 'dark'];
const states = ['home', 'dialog'];
const widths = [720, 620, 520, 440, 390];
const sampleHeight = 126;
// Existing maximum horizontal errors, in logical pixels. Ratchet down as
// measurement improves. Vertical and length checks apply to every sample.
const limits = {720: 0.5, 620: 0.5, 520: 0.5, 440: 0.5, 390: 1};

function scan(image) {
  const { width, height } = image.getSize();
  assert.deepEqual([width, height], [1520, 1520], 'Expected 760x760 viewport at 2x');
  const data = image.toBitmap(); // BGRA on supported macOS targets.
  const groups = widths.map(() => []);
  for (let y = 0; y < height; y++) {
    let line = null;
    for (let x = 0; x < width; x++) {
      const i = (y * width + x) * 4;
      if (!(data[i + 2] > 245 && data[i + 1] < 10 && data[i] < 10)) continue;
      let end = x + 1;
      while (end < width) {
        const j = (y * width + end) * 4;
        if (!(data[j + 2] > 245 && data[j + 1] < 10 && data[j] < 10)) break;
        end++;
      }
      if (end - x >= 12) {
        assert(!line, 'Overlapping bar samples at y=' + y / 2);
        let edge = end;
        while (edge < width) {
          const j = (y * width + edge) * 4;
          if ([0, 1, 2].some(k => Math.abs(data[j + k] - 102) > 1)) break;
          edge++;
        }
        line = { x: x / 2, y: y / 2, fill: (end - x) / 2, track: (edge - x) / 2, height: 0.5 };
      }
      x = end - 1;
    }
    if (!line) continue;
    const group = groups[Math.floor(y / 2 / sampleHeight)];
    assert(group, 'Bar outside the measurement region');
    const bar = group.at(-1);
    if (bar && bar.y + bar.height === line.y) {
      for (const key of ['x', 'fill', 'track']) assert.equal(line[key], bar[key], 'Inconsistent bar ' + key);
      bar.height += 0.5;
    } else group.push(line);
  }
  return groups;
}

function compare(frames, cells, maxDx = undefined) {
  if (maxDx !== undefined) assert(Number.isFinite(maxDx) && maxDx >= 0, 'Invalid NETCATTY_TABLE_MAX_DX');
  const failures = [], measurements = [];
  const summary = widths.map((width, index) => {
    const stats = {width, limit: Math.min(maxDx ?? Infinity, limits[width]), dx: 0, dy: 0, fill: 0, track: 0, n: 0};
    for (const [name, capture] of Object.entries(frames)) {
      for (const state of states) {
        const bars = capture[state][index];
        assert.equal(bars.length, 2, name + '/' + state + ' missing or extra bars at ' + width);
        for (const [row, bar] of bars.entries()) {
          if (bar.fill !== [80, 60][row] || bar.track !== 80) failures.push({ name, state, width, row, bar });
        }
      }
      if (capture.home[index][0].x === capture.dialog[index][0].x) failures.push({ name, width, issue: 'Swap did not move the first bar' });
    }
    for (const theme of themes) for (const state of states) {
      for (const row of [0, 1]) {
        const ref = frames.electron[state][index][row], bar = frames[theme][state][index][row];
        const delta = {dx: bar.x - ref.x, dy: bar.y - ref.y, fill: bar.fill - ref.fill, track: bar.track - ref.track};
        for (const [key, value] of Object.entries(delta)) stats[key] = Math.max(stats[key], Math.abs(value));
        stats.n++;
        const sample = {theme, state, width, row, ref, bar, delta};
        measurements.push(sample);
        if (Math.abs(delta.dx) > stats.limit || Math.abs(delta.dy) > 0.5 || delta.fill || delta.track || bar.height !== ref.height) {
          failures.push(sample);
        }
      }
    }
    const samples = cells.filter(sample => sample.width === width);
    assert.equal(samples.length, states.length * themes.length);
    for (const {theme, state, delta} of samples) {
      for (const [key, value] of Object.entries(delta)) stats[key] = Math.max(stats[key] ?? 0, value);
      if (delta.wraps || delta.inkWidth > 0.5 || delta.textY > 1 || delta.edge > (width === 390 ? 2 : 0)) {
        failures.push({theme, state, width, delta});
      }
    }
    return stats;
  });
  return {summary, measurements, failures};
}
module.exports = {scan, compare, widths, sampleHeight, themes, states};
