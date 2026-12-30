// Run in Electron to reuse its PNG decoder. Only test fixtures are accepted.
const { app, nativeImage } = require('electron');
const { readFileSync, writeFileSync, mkdirSync, mkdtempSync, rmSync } = require('node:fs');
const { join, resolve } = require('node:path');
const { createHash } = require('node:crypto');
const assert = require('node:assert/strict');
const { isDeepStrictEqual } = require('node:util');
const { pngColorTags } = require('./png-color.cjs');
const [reference, actual, output] = process.argv.slice(2, 5).map((dir) => resolve(dir));
assert(output, 'Supply the reference run, native capture folder and diff output folder');
mkdirSync(output, { recursive: true });
const profile = mkdtempSync(join(output, '.diff-'));
app.setPath('userData', profile);
app.dock?.hide();
function read(file, width) {
  const buffer = readFileSync(file);
  const image = nativeImage.createFromBuffer(buffer);
  assert.deepEqual(image.getSize(), { width: width * 2, height: 1520 }, file);
  return {
    bitmap: image.toBitmap(),
    sha256: createHash('sha256').update(buffer).digest('hex'),
    colorTags: pngColorTags(buffer),
  };
}
// Interior of the prefilled name field in the fixed 380px connection drawer.
// Check the actual glyphs, not the presence of a string in the view tree.
// A page-wide mean barely changes when dark text is drawn on a dark input.
function checkNameInk(bitmap, width, theme, name) {
  let ink = 0;
  for (let y = 312 * 2; y < 336 * 2; y++) {
    for (let x = (width - 356) * 2; x < (width - 215) * 2; x++) {
      const i = (y * width * 2 + x) * 4;
      const brightness = (bitmap[i] + bitmap[i + 1] + bitmap[i + 2]) / 3;
      if (theme === 'midnight' ? brightness > 150 : brightness < 105) ink++;
    }
  }
  assert(ink >= 75 && ink < 5000, 'Missing or unreadable connection name in ' + name + ' (' + ink + ' pixels)');
}

// Sample navigation has a fixed 272px panel at both viewport widths.
// A blank anonymous text item used to push the entire list down a line.
// Dropping margin-left:auto also left the counts next to the table names.
// Require all three counters at the expected edge, independent of the
// much larger editor area, before recording any aggregate difference.
function checkTableCounts(bitmap, width, theme, name) {
  for (const center of [242, 269, 296]) {
    let ink = 0;
    for (let y = 2 * (center - 7); y < 2 * (center + 7); y++) {
      for (let x = 2 * 246; x < 2 * 258; x++) {
        const i = (y * width * 2 + x) * 4;
        const brightness = (bitmap[i] + bitmap[i + 1] + bitmap[i + 2]) / 3;
        if (theme === 'midnight' ? brightness > 100 : brightness < 165) ink++;
      }
    }
    assert(ink >= 12 && ink < 200, 'Missing or misplaced count in ' + name + ' at ' + center + ' (' + ink + ' pixels)');
  }
}

// The English sample has a single unbroken Messages label and a separate
// count. If the button shrinks below its content, the badge covers the last
// letters. Check actual ink on both sides of the gap in the fixed 2x capture.
function resultCountGap(bitmap, width, name) {
  const green = (x, y) => bitmap[(y * width * 2 + x) * 4 + 1];
  const bg = green(550, 796);
  const offset = width === 760 ? 0 : 18;
  let end = -Infinity, start = Infinity;
  for (let x = 900 + offset; x < 1070 + offset; x++) {
    for (let y = 770; y < 823; y++) {
      if (Math.abs(green(x, y) - bg) <= 50) continue;
      if (x < 1036 + offset) end = x;
      else start = Math.min(start, x);
      break;
    }
  }
  assert(Number.isFinite(end) && Number.isFinite(start) && end >= 1014 + offset &&
    start >= 1043 + offset && start - end >= 20, 'Misplaced result message count: ' + name);
  return start - end - 1;
}

// In the narrow Chinese result toolbar both sides of the search field
// are visible. Scan the straight borders, excluding glyphs and corners.
function resultFilterBounds(bitmap, width, name) {
  const green = (x, y) => bitmap[(y * width * 2 + x) * 4 + 1];
  const bg = green(1010, 796);
  const edges = [];
  for (let x = 1015; x < 1415; x++) {
    let height = 0;
    for (let y = 776; y < 820; y++)
      if (Math.abs(green(x, y) - bg) > 10) height++;
    if (height > 34) edges.push(x);
  }
  assert(edges.length === 4 && edges[1] === edges[0] + 1 && edges[3] === edges[2] + 1,
    'Missing result filter borders: ' + name);
  return { x: edges[0], width: edges[3] - edges[0] + 1 };
}

// Inspect the drawer itself. Text in its compressed sibling must never
// count as evidence of a visible search field, title or close button.
function checkHistory(bitmap, width, panel, name) {
  const green = (x, y) => bitmap[(Math.floor(y * 2) * width * 2 + Math.floor(x * 2)) * 4 + 1];
  const bg = green(panel.x + 8, panel.y + 8);
  // Both layouts use an opaque, one-logical-pixel left edge.
  const y = panel.y + panel.height / 2;
  assert(Math.abs(green(panel.x, y) - bg) >= 10 && green(panel.x + 1, y) === bg,
    'Misplaced history panel: ' + name);
  for (const part of [panel.title, panel.subtitle, panel.close, ...panel.tabs, panel.search, panel.empty]) {
    // Exclude the search border and icon so the placeholder must be visible.
    const inset = part === panel.search ? 32 : 2;
    let ink = 0;
    for (let y = part.y + 2; y < part.y + part.height - 2; y += 0.5)
      for (let x = part.x + inset; x < part.x + part.width - 2; x += 0.5)
        if (Math.abs(green(x, y) - bg) > 50) ink++;
    assert(ink >= (part === panel.close ? 18 : 70),
      'Missing ' + part.label + ' in ' + name + ' (' + ink + ' pixels)');
  }
}

function compare(name, ref, seen, width) {
  const pixels = Buffer.alloc(ref.bitmap.length);
  let changes = 0,
    total = 0,
    max = 0;
  for (let i = 0; i < pixels.length; i += 4) {
    let delta = 0;
    for (let ch = i; ch < i + 4; ch++) delta = Math.max(delta, Math.abs(ref.bitmap[ch] - seen.bitmap[ch]));
    if (delta > 0) changes++;
    total += delta;
    max = Math.max(max, delta);
    pixels[i + 2] = Math.min(255, delta * 4);
    pixels[i + 3] = 255;
  }
  const count = pixels.length / 4;
  const diff = nativeImage.createFromBitmap(pixels, { width: width * 2, height: 1520 });
  writeFileSync(join(output, name), diff.toPNG());
  const colorTags = { reference: ref.colorTags, actual: seen.colorTags };
  return { name, reference: ref.sha256, actual: seen.sha256, changes, count, mean: total / count, max, colorTags };
}
// Decode fixtures synchronously. Starting Chromium here can recreate an
// already deleted profile during shutdown and leave one directory per run.
function compareRun() {
    const results = [];
    const manifest = JSON.parse(readFileSync(join(actual, 'gpui.json')));
    const { records, forms, sample, tools, context } = manifest;
    const { plugins, count } = require('./gpui/frames.cjs').plan(manifest);
    assert.equal(records.length, count, 'Incomplete native captures');
    const locale = records[0]?.locale;
    assert.ok(['en', 'zh-CN'].includes(locale) && records.every((r) => r.locale === locale),
      'Use one language per comparison');
    const suffix = locale === 'en' ? '' : '-zh-CN';
    const expected = new Map();
    for (const [plugin, stages] of Object.entries(plugins)) {
      const refDir = 'electron-' + plugin;
      const frames = JSON.parse(readFileSync(join(reference, refDir, 'electron.json'))).records;
      for (const [stage, fixture] of stages)
        for (const width of [760, 1100])
          for (const theme of ['light', 'dark']) {
            expected.set([plugin, stage, width, theme].join('-') + suffix + '.png',
              refDir + '/' + [theme, width, fixture].join('-') + '.png');
          }
      for (const capture of records.filter((r) => r.plugin === plugin)) {
        const { name, width, theme, image } = capture;
        assert.equal(name, require('node:path').basename(name));
        assert.equal(capture.reference, expected.get(name), 'Mismatched stage: ' + name);
        const frame = frames.find((r) => refDir + '/' + r.name === capture.reference);
        assert(frame && frame.name === require('node:path').basename(frame.name), capture.reference);
        for (const key of ['width', 'height', 'scale', 'locale', 'theme'])
          assert.equal(capture[key], frame[key], key);
        assert.equal(capture.epoch, 1797681600000);
        assert.equal(capture.font, '.SystemUIFont');
        assert.equal(frame.font, 'system-ui, sans-serif');
        assert.ok(Math.abs(frame.fontAdvance - capture.fontAdvance) < 0.02,
          'Different system font metrics: ' + frame.fontAdvance + ' vs ' + capture.fontAdvance);
        const ref = read(join(reference, capture.reference), width);
        assert.equal(ref.sha256, frame.image, 'Reference image changed');
        const seen = read(join(actual, name), width);
        assert.equal(seen.sha256, image, 'Native image changed');
        if (manifest.fleet && name.startsWith('monitor-alerts-')) {
          require('./monitor/toolbar-ink.cjs').checkToolbar(ref.bitmap, seen.bitmap, width, name);
          require('./monitor/alerts-check.cjs').checkAlerts(ref.bitmap, seen.bitmap, width, theme, locale, name);
        }
        if (manifest.fleet && locale === 'zh-CN' && name.startsWith('monitor-services-')) {
          require('./monitor/toolbar-ink.cjs').checkCounter(ref.bitmap, seen.bitmap, width, theme, name);
        }
        if (tools && name.startsWith('database-home-')) {
          require('./db/welcome-ink.cjs').checkWelcomeCards(ref.bitmap, seen.bitmap, width, frame, name);
        }
        if (tools && name.startsWith('database-history-')) {
          const { panel } = frame.history;
          assert.equal(panel.x, width - Math.min(400, width / 2));
          checkHistory(ref.bitmap, width, panel, capture.reference);
          checkHistory(seen.bitmap, width, panel, name);
          require('./db/welcome-ink.cjs').checkWelcomeInk(ref.bitmap, seen.bitmap, width, frame, name);
        }
        if (tools && name.startsWith('database-tools-')) {
          const { checkToolsInk } = require('./db/tools-ink.cjs');
          assert.equal(frame.tools.items.length, 4);
          assert.ok(frame.tools.popup);
          checkToolsInk(ref.bitmap, width * 2, frame.tools);
          checkToolsInk(seen.bitmap, width * 2, frame.tools);
        }
        if (sample && /^database-(connected|query)-/.test(name)) {
          checkTableCounts(ref.bitmap, width, theme, capture.reference);
          checkTableCounts(seen.bitmap, width, theme, name);
        }
        if (forms && /^database-(neo4j|postgres)-[0-9]/.test(name)) {
          checkNameInk(ref.bitmap, width, theme, capture.reference);
          checkNameInk(seen.bitmap, width, theme, name);
        }
        if (forms && name.includes('-bottom-')) {
          const top = read(join(actual, name.replace('-bottom-', '-')), width);
          assert.notEqual(top.sha256, seen.sha256, 'Form did not scroll: ' + name);
          // Keep clear of the 380px drawer and its shadow. Scrolling over
          // that layer must leave the welcome page underneath stationary.
          const right = 2 * (width - 430) * 4;
          for (let y = 0; y < 1520; y++) {
            const start = y * width * 8;
            assert(top.bitmap.subarray(start, start + right).equals(seen.bitmap.subarray(start, start + right)),
              'Scrolled behind the overlay: ' + name + ' row ' + y);
          }
        }
        const result = compare(name, ref, seen, width);
        if (manifest.chart && name.startsWith('database-dashboard-')) {
          result.dashboardAction = require('./db/dashboard-ink.cjs')
            .checkDashboardAction(ref.bitmap, seen.bitmap, width, name);
        }
        if (manifest.fleet && name.startsWith('monitor-widgets-')) {
          result.widgets = require('./monitor/toolbar-ink.cjs')
            .checkWidgets(ref.bitmap, seen.bitmap, width, theme, name);
        }
        if (locale === 'en' && name.startsWith('database-result-')) {
          const gap = resultCountGap(ref.bitmap, width, capture.reference);
          result.messageGap = resultCountGap(seen.bitmap, width, name);
          assert(Math.abs(result.messageGap - gap) <= 3, 'Result message spacing changed: ' + name);
        }
        if (locale === 'zh-CN' && width === 760 && name.startsWith('database-result-')) {
          const field = resultFilterBounds(ref.bitmap, width, capture.reference);
          result.filter = resultFilterBounds(seen.bitmap, width, name);
          assert(field.width === 360 && result.filter.width === field.width &&
            Math.abs(result.filter.x - field.x) <= 3, 'Result filter resized or misplaced: ' + name);
        }
        if ((sample || context) && !name.startsWith('database-home-'))
          result.toast = require('./db/toast-ink.cjs').checkToastInk(ref.bitmap, seen.bitmap, width, name);
        if (context && /^database-(customers|reopened)-/.test(name))
          result.menu = require('./db/context-ink.cjs').checkContextInk(ref.bitmap, seen.bitmap, width, frame.popover, name);
        if (context && /^database-(outside|escape)-/.test(name)) {
          const before = read(join(actual, name.replace(/-(outside|escape)-/, '-connected-')), width);
          // With Escape the pointer remains over customers. Only that row may
          // be highlighted. The rest of the sidebar must be restored exactly.
          const stride = width * 2 * 4;
          for (let y = 2 * 258; y < 2 * 650; y++) {
            const start = stride * y;
            assert(before.bitmap.subarray(start, start + 2 * 270 * 4)
              .equals(seen.bitmap.subarray(start, start + 2 * 270 * 4)),
              'Menu still covers navigation after dismissal: ' + name);
          }
        }
        results.push(result);
        expected.delete(name);
      }
    }
    assert.equal(expected.size, 0, 'Missing required native capture');
    assert.equal(new Set(results.map((r) => r.name)).size, records.length);
    writeFileSync(join(output, 'comparison.json'), JSON.stringify(results, null, 2));
    const taggedDifferently = results.filter(({ colorTags }) =>
      !isDeepStrictEqual(colorTags.reference, colorTags.actual));
    if (taggedDifferently.length) {
      console.warn(taggedDifferently.length, 'frames have different PNG color metadata.',
        'Check capture settings and regenerate references in sRGB. All pixel differences are retained.');
    }
    const different = results.filter((r) => r.changes > 0).length;
    console.log(different, 'of', results.length, 'frames differ. Review all non-empty diffs.');
    return different && !process.argv.includes('--record-only') ? 1 : 0;
}

let status = 2;
try {
  status = compareRun();
} catch (error) {
  console.error(error);
} finally {
  rmSync(profile, { recursive: true, force: true });
  app.exit(status);
}
