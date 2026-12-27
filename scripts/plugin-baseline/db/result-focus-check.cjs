// Compare the real V1 result toolbar at 2x. Measure the table independently
// of the focused control, so a floating button alone cannot pass this check.
const { app, nativeImage } = require('electron');
const assert = require('node:assert/strict');
const { readFileSync, existsSync, mkdtempSync, rmSync, writeFileSync } = require('node:fs');
const { join, resolve } = require('node:path');

const [reference, run] = process.argv.slice(2).map(p => resolve(p));
assert(run && reference, 'Supply Electron result-focus and native bilingual capture directories');
const profile = mkdtempSync(join(run, '.focus-check-'));
app.setPath('userData', profile);
app.dock?.hide();

function read(path, w) {
  const image = nativeImage.createFromPath(path);
  assert.deepEqual(image.getSize(), { width: w, height: 1520 }, path);
  return image.toBitmap();
}

// Locate the same column text in every frame, independently of subpixel
// font differences between the two engines. Compare within one renderer.
function displacement(initial, current, w, label) {
  const matches = [];
  const end = w - 120;
  for (let dx = 0; dx <= 300; dx++) {
    let same = true;
    for (const y of [865, 880, 923, 934, 983]) {
      const start = (y * w + 890) * 4;
      const finish = (y * w + end) * 4;
      if (!initial.subarray(start, finish).equals(current.subarray(start - dx * 4, finish - dx * 4))) {
        same = false;
        break;
      }
    }
    if (same) matches.push(dx);
  }
  assert.equal(matches.length, 1, 'Ambiguous table motion in ' + label);
  return matches[0] / 2;
}

function outline(bitmap, w, label) {
  const rows = [];
  for (let y = 760; y < 836; y++) {
    let blue = 0;
    for (let x = w - 210; x < w; x++) {
      const i = (y * w + x) * 4;
      if (bitmap[i] - bitmap[i + 2] > 110) blue++;
    }
    if (blue) rows.push({ y, blue });
  }
  const edge = rows.filter(r => r.blue > 85);
  assert.equal(edge.length, 8, 'Expected two thin horizontal focus strokes on ' + label);
  assert(rows.length >= 54 && rows.length <= 66, 'Missing vertical stroke on ' + label);
  assert(rows.slice(5, -5).every(r => r.blue <= 12), 'Filled transparent button on ' + label);
  return { width: Math.max(...edge.map(r => r.blue)), top: edge[0].y, bottom: edge.at(-1).y };
}

function check(locale, width, theme) {
  const w = width * 2;
  const input = join(reference, locale, 'electron-database');
  const suffix = '-' + width + '-' + theme + (locale === 'en' ? '' : '-zh-CN') + '.png';
  const dir = existsSync(join(run, locale)) ? join(run, locale) : run;
  const native = stage => read(join(dir, 'database-result' + stage + suffix), w);
  const name = theme + '-' + width + '-04-sql-result-grid';
  const records = JSON.parse(readFileSync(join(input, 'electron.json'), 'utf8')).records;
  const expected = records.find(r => r.name === name + '.png').keyboard;
  const initial = native('');
  const readings = {};
  for (const [stage, key] of [['field', 'field'], ['export', 'export'], ['back', 'reverse'], ['start', 'result']]) {
    const bitmap = native('-' + stage);
    const label = stage + suffix;
    const measured = displacement(initial, bitmap, w, label);
    const goal = expected[key].pane.scrollLeft;
    assert(Math.abs(measured - goal) <= (goal ? 3 : 0), label + ' moved ' + measured + ', expected ' + goal);
    readings[key] = { measured, goal };
    if (stage === 'export') {
      const ref = outline(read(join(input, name + '-export.png'), w), w, 'reference ' + label);
      const seen = outline(bitmap, w, label);
      for (const prop of ['width', 'top', 'bottom'])
        assert(Math.abs(ref[prop] - seen[prop]) <= 5, label + ' focus ' + prop + ' differs');
      readings.outline = { ref, seen };
    }
  }
  assert.equal(readings.reverse.measured, readings.export.measured);
  return { locale, width, theme, readings };
}

app.whenReady().then(() => {
  const reports = [];
  for (const lang of ['en', 'zh-CN']) for (const width of [760, 1100])
    for (const theme of ['light', 'dark']) reports.push(check(lang, width, theme));
  writeFileSync(join(run, 'result-focus.json'), JSON.stringify(reports, null, 2) + '\n');
  console.log(reports.length + ' result focus sequences passed');
}).catch(error => {
  console.error(error);
  process.exitCode = 1;
}).finally(() => {
  rmSync(profile, { recursive: true, force: true });
  app.exit(process.exitCode || 0);
});
