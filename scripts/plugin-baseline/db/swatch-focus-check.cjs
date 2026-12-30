// Verify the focused swatch in the actual 2x viewport. Compare the paint
// outside the blue fill to the selected "none" outline in the same theme.
const { app, nativeImage } = require('electron');
const assert = require('node:assert/strict');
const { readFileSync, writeFileSync, mkdtempSync, rmSync } = require('node:fs');
const { resolve, join } = require('node:path');

const [ref, run] = process.argv.slice(2).map(p => resolve(p));
assert(ref && run);
const profile = mkdtempSync(join(run, '.swatch-profile-'));
app.setPath('userData', profile);
app.dock?.hide();

function pixels(path, width) {
  const image = nativeImage.createFromPath(path);
  assert.deepEqual(image.getSize(), { width, height: 1520 }, path);
  const data = image.toBitmap();
  return (x, y) => {
    const i = (Math.floor(x) + Math.floor(y) * width) * 4;
    return [data[i + 2], data[i + 1], data[i]];
  };
}
const delta = (a, b) => Math.max(...a.map((v, i) => Math.abs(v - b[i])));

function inspect(before, after, width) {
  const at = pixels(before, width);
  const restored = pixels(after, width);
  // The emerald fill is unique to the tag strip and is not focused.
  const emerald = [16, 185, 129];
  let count = 0, x = 0, y = 0, leftOver = 0;
  for (let i = width - 730; i < width - 250; ++i) {
    for (let j = 550; j < 970; ++j) {
      if (delta(at(i, j), emerald) < 5) {
        x += i + 0.5;
        y += j + 0.5;
        count++;
      }
      if (delta(restored(i, j), emerald) < 5) leftOver++;
    }
  }
  assert(count > 1100 && count < 1320, 'Missing emerald swatch in ' + before);
  assert(leftOver < 20, 'Form still visible after Escape in ' + after);
  x = Math.round(x / count);
  y = Math.round(y / count);
  const blue = x - 60;
  assert(delta(at(blue, y), [59, 130, 246]) < 5, 'Wrong focus target');
  const ring = at(blue - 60, y - 26);
  assert(delta(ring, at(blue, y)) > 25, 'Outline and fill not distinguishable');
  let matching = 0;
  for (let i = 0; i < 32; i++) {
    const phase = i * Math.PI / 16;
    if (delta(at(blue + 20 * Math.cos(phase), y + 20 * Math.sin(phase)), ring) < 24) matching++;
  }
  assert(matching >= 26, 'No blue swatch keyboard outline in ' + before + ': ' + matching);
  return { x: blue, y, matching };
}

function compare() {
  const records = [];
  for (const locale of ['en', 'zh-CN']) {
    const folder = join(ref, locale, 'electron-database');
    const frames = JSON.parse(readFileSync(join(folder, 'electron.json'))).records;
    for (const width of [1100, 760]) for (const theme of ['light', 'dark']) {
      const series = frames.find(r => r.name === theme + '-' + width + '-03-swatch.png').keyboard;
      assert.equal(series.length, 34);
      assert.deepEqual(series.at(-1).escapes, [true]);
      const native = readFileSync(join(run, [locale, width, theme].join('-') + '.log'), 'utf8');
      const actions = Array.from(native.matchAll(/swatch (\w+) read-only=(true|false)/g), m => m.slice(1));
      const expected = [['none', 'false']];
      let color = 'none', checked = false;
      for (const { clicks } of series) for (const item of clicks) {
        if (item === 'readOnly') checked = !checked;
        else color = item;
        expected.push([color, String(checked)]);
      }
      assert.deepEqual(actions, expected);
      assert(native.includes('released swatches and form inputs') && native.includes('test result: ok. 1 passed;'));
      const label = theme + '-' + width;
      const suffix = width + '-' + theme + (locale === 'en' ? '' : '-zh-CN') + '.png';
      const browser = inspect(join(folder, label + '-before-escape.png'),
        join(folder, label + '-04-after-escape.png'), 2 * width);
      const gpui = inspect(join(run, 'database-before-escape-' + suffix),
        join(run, 'database-after-escape-' + suffix), 2 * width);
      const distance = Math.hypot(browser.x - gpui.x, browser.y - gpui.y);
      assert(distance <= 4, 'Misplaced swatch focus ' + distance);
      records.push({ locale, width, theme, keys: series.length, activations: expected.length - 1,
        browser, gpui, distance });
    }
  }
  writeFileSync(join(run, 'swatch-focus.json'), JSON.stringify(records, null, 2) + '\n');
  console.log(records.length + ' keyboard sequences passed');
}

app.whenReady().then(compare).catch(e => {
  console.error(e);
  process.exitCode = 1;
}).finally(() => {
  rmSync(profile, { recursive: true, force: true });
  app.exit(process.exitCode ?? 0);
});
