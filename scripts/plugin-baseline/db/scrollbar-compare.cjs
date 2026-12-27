// Run under Electron with the two bilingual BI capture folders.
const { app, nativeImage } = require('electron');
const { createHash } = require('node:crypto');
const { mkdtempSync, readFileSync, rmSync } = require('node:fs');
const { join, resolve } = require('node:path');
const assert = require('node:assert/strict');

const [reference, actual] = process.argv.slice(2, 4).map(dir => resolve(dir));
assert(actual, 'Supply Electron and GPUI run folders');
const profile = mkdtempSync(join(actual, '.scroll-diff-'));
app.setPath('userData', profile);
app.dock?.hide();

// At 2x the last 10 logical pixels are clear of cards and the notice.
// Sample down the thumb centre and compare it to the adjacent background.
// Crop out the header at the top and the notice near the bottom.
function stripe(path, width) {
  const bytes = readFileSync(path);
  const image = nativeImage.createFromBuffer(bytes);
  assert.deepEqual(image.getSize(), { width: width * 2, height: 1520 }, path);
  const buffer = image.toBitmap();
  const ink = [];
  const colors = [];
  for (let y = 320; y < 1120; y++) {
    const rowEnd = (y + 1) * width * 2 * 4;
    const center = rowEnd - 6 * 4;
    if (buffer.readUInt32LE(center) !== buffer.readUInt32LE(rowEnd - 20 * 4)) ink.push(y);
    colors.push(...buffer.subarray(center, center + 4));
  }
  return { ink, colors, digest: createHash('sha256').update(bytes).digest('hex') };
}

// The narrow dashboard also contains a two-axis result pane below the
// chart. Its vertical thumb starts beside the sticky heading and ends
// before the bottom track. Sample the middle of its 15px gutter at 2x.
function resultThumbs(path, theme) {
  const image = nativeImage.createFromBuffer(readFileSync(path));
  assert.deepEqual(image.getSize(), { width: 1520, height: 1520 }, path);
  const pixels = image.toBitmap();
  // Distinguish the neutral thumb from the system track. The horizontal
  // stripe also crosses a faint shadow cast by the transient notice.
  function span(first, end, read) {
    const ink = [];
    for (let i = first; i < end; i++) {
      if (Math.abs(read(i) - (theme === 'light' ? 193 : 107)) < 25) ink.push(i);
    }
    assert(ink.length && ink.length === ink.at(-1) - ink[0] + 1, path + ' missing or split thumb');
    return [ink[0], ink.at(-1)];
  }
  return {
    vertical: span(1252, 1466, y => pixels[(y * 1520 + 1505) * 4]),
    horizontal: span(547, 1490, x => pixels[(1452 * 1520 + x) * 4]),
  };
}

// An overflow-x toolbar can have a hidden track but still needs its CSS
// minimum height. Losing one CSS pixel shifts the entire result stack.
// Sample above and below the query glyphs at x=419 CSS px, clear of
// buttons and icons in all eight captures of the stock query.
function chartEdges(path, width) {
  const image = nativeImage.createFromBuffer(readFileSync(path));
  assert.deepEqual(image.getSize(), { width: width * 2, height: 1520 }, path);
  const bitmap = image.toBitmap();
  const pixel = y => bitmap.readUInt32LE((y * width * 2 + 838) * 4);
  const edges = (start, end, count = 2) => {
    const positions = [];
    for (let y = start; y < end; y++) {
      if (pixel(y) !== pixel(y - 1)) positions.push(y);
    }
    assert.equal(positions.length, count, path + ' missing or ambiguous edge near ' + start);
    return positions;
  };
  return {
    toolbar: edges(228, 241),
    activeLine: [...edges(246, 257, 1), ...edges(288, 300, 1)],
    divider: edges(755, 764),
    chart: width === 760 ? edges(1046, 1058) : edges(926, 936),
  };
}

function compare(lang, theme, width, pkg) {
  const name = [lang, theme, width].join('-');
  const chartSuffix = lang === 'en' ? '.png' : '-' + lang + '.png';
  const expectedEdges = chartEdges(join(reference, lang, 'electron-database', theme + '-' + width + '-05-sql-chart.png'), width);
  const measuredEdges = chartEdges(join(actual, lang, 'database-chart-' + width + '-' + theme + chartSuffix), width);
  assert.deepEqual(measuredEdges, expectedEdges, name + ' toolbar and result placement');
  const report = { name, package: pkg, chartEdges: measuredEdges, states: {} };
  for (const step of ['rest', 'enter', 'thumb', 'drag', 'leave']) {
    const label = name + '-' + step;
    const suffix = lang === 'en' ? '' : '-' + lang;
    const ref = step === 'rest' ? '06-bi-dashboard' : 'scroll-' + step;
    const native = step === 'rest' ? 'dashboard' : 'scroll-' + step;
    const a = stripe(join(reference, lang, 'electron-database', theme + '-' + width + '-' + ref + '.png'), width);
    const b = stripe(join(actual, lang, 'database-' + native + '-' + width + '-' + theme + suffix + '.png'), width);
    if (step === 'rest' && width === 760) {
      const start = theme + '-760-06-bi-dashboard.png';
      const end = 'database-dashboard-760-' + theme + suffix + '.png';
      const expected = resultThumbs(join(reference, lang, 'electron-database', start), theme);
      const measured = resultThumbs(join(actual, lang, end), theme);
      assert.deepEqual(measured, expected, label + ' result pane thumb');
      report.resultThumbs = measured;
    }
    if (step === 'thumb' || step === 'drag') {
      assert(a.ink.length > 0 && a.ink.length === a.ink.at(-1) - a.ink[0] + 1, label + ' invalid thumb');
      assert.equal(a.ink.includes(400), step === 'thumb', label + ' expected drag displacement');
    } else {
      assert.equal(a.ink.length, 0, label + ' expected hidden thumb');
    }
    assert.equal(b.ink.length, a.ink.length, label + ' wrong number of visible pixels');
    assert.deepEqual(b.ink, a.ink, label + ' wrong position');
    // The two rounded ends rasterize differently. Only the first and last
    // painted rows at a real edge get that allowance, never the crop edge.
    let interior = 0, edge = 0;
    a.colors.forEach((v, i) => {
      const y = 320 + Math.floor(i / 4);
      const delta = Math.abs(v - b.colors[i]);
      if ((y > 320 && y === a.ink[0]) || (y < 1119 && y === a.ink.at(-1))) {
        edge = Math.max(edge, delta);
      } else {
        interior = Math.max(interior, delta);
      }
    });
    assert(interior <= 1 && edge <= 3, label + ' channel deltas ' + [interior, edge]);
    report.states[step] = {
      visible: b.ink.length, first: b.ink[0], last: b.ink.at(-1), interior, edge,
      reference: a.digest, actual: b.digest,
    };
  }
  return report;
}

let status = 1;
try {
  const reports = [];
  let pkg;
  for (const lang of ['en', 'zh-CN']) {
    const run = JSON.parse(readFileSync(join(actual, lang, 'gpui.json'), 'utf8'));
    assert(run.chart && run.scrollbarGestures, 'Capture dashboard gestures in both languages');
    assert.equal(run.timerScale, 1, 'Use original timer delays for acceptance');
    pkg ??= run.records[0].package;
    assert(pkg && run.records.every(r => r.locale === lang && r.package === pkg), 'Mixed packages or locales');
    for (const theme of ['light', 'dark']) {
      for (const width of [1100, 760]) reports.push(compare(lang, theme, width, pkg));
    }
  }
  console.log(JSON.stringify(reports, null, 2));
  status = 0;
} catch (error) {
  console.error(error);
} finally {
  rmSync(profile, { recursive: true, force: true });
  app.exit(status);
}
