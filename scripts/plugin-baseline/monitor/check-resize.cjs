// Run in Electron, point at the output of resize.mjs and the native captures.
const { app, nativeImage } = require('electron');
const { join, resolve } = require('node:path');
const { mkdtempSync, readFileSync, rmSync, writeFileSync } = require('node:fs');
const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const [ref, actual] = process.argv.slice(2).map((path) => resolve(path));
const profile = mkdtempSync(join(actual, '.comparison-'));
app.setPath('userData', profile);
app.dock?.hide();
const results = [];
const sha = (data) => createHash('sha256').update(data).digest('hex');

function compare(record, stage) {
  const { width, theme, language } = record;
  const suffix = language === 'en' ? '' : '-' + language;
  const name = 'monitor-' + stage.stage + '-' + width + '-' + theme + suffix + '.png';
  const expected = readFileSync(join(ref, language, stage.name));
  assert.equal(sha(expected), stage.sha256);
  const png = readFileSync(join(actual, language, name));
  const [reference, native] = [expected, png].map((bytes) => {
    const image = nativeImage.createFromBuffer(bytes);
    assert.deepEqual(image.getSize(), { width: width * 2, height: 1520 });
    return image.toBitmap();
  });
  const { x, y, height, width: w } = stage.field;
  const left = Math.round(2 * x),
    top = Math.round(2 * y);
  const bottom = top + 2 * height,
    right = left + 2 * w;
  const pixel = (x, y) => 4 * (2 * width * y + x);
  const green = (x, y) => native[pixel(x, y) + 1];
  const bg = green(right - 36, bottom - 10);
  // Test the border itself, plus the fill and exterior on both sides of it.
  for (const [x, y, dx, dy] of [
    [left, top + 13, 1, 0],
    [right - 1, top + 13, -1, 0],
    [right - 36, top, 0, 1],
    [right - 36, bottom - 1, 0, -1],
  ]) {
    const edge = green(x, y);
    assert(
      Math.abs(edge - bg) > 4 &&
        Math.abs(edge - green(x - dx * 3, y - dy * 3)) > 4 &&
        Math.abs(green(x + dx * 4, y + dy * 4) - bg) <= 4,
      name + ' edge at ' + x + ',' + y,
    );
  }
  // Ignore the blinking caret. At minimum height only the top strokes
  // remain visible, clipped by the field's lower border in both renderers.
  function textBounds(bitmap) {
    let first = Infinity,
      last = -1,
      end = -1;
    for (let row = top + 4; row < bottom - 2; row++) {
      const base = bitmap[pixel(right - 36, row) + 1];
      for (let col = left + 25; col < left + 130; col++) {
        if (Math.abs(bitmap[pixel(col, row) + 1] - base) < 60) continue;
        first = Math.min(first, row - top);
        last = Math.max(last, row - top);
        end = Math.max(end, col - left);
      }
    }
    return last < 0 ? [] : [first, last, end];
  }
  const expectedInk = textBounds(reference),
    ink = textBounds(native);
  assert.equal(ink.length, expectedInk.length, name + ' text visibility');
  for (const [index, value] of ink.entries()) {
    assert(Math.abs(value - expectedInk[index]) <= 2, name + ' text bounds ' + ink + ' vs ' + expectedInk);
  }
  let grip = 0,
    diff = 0;
  const hash = createHash('sha256');
  for (let row = top; row < bottom; row++) {
    hash.update(native.subarray(pixel(left, row), pixel(right, row)));
    for (let col = left; col < right; col++) {
      if (
        col >= right - 22 &&
        col < right - 2 &&
        row >= bottom - 22 &&
        row < bottom - 2 &&
        Math.abs(green(col, row) - bg) > 35
      )
        grip++;
      const i = pixel(col, row);
      for (let k = 0; k < 3; k++) diff += Math.abs(reference[i + k] - native[i + k]);
    }
  }
  assert(grip >= 20, name + ' missing resize handle');

  return {
    name,
    language,
    sha256: sha(png),
    field: stage.field,
    grip,
    ink,
    expectedInk,
    meanFieldDifference: diff / (12 * w * height),
    fieldSha256: hash.digest('hex'),
  };
}

try {
  for (const language of ['en', 'zh-CN']) {
    const { records } = JSON.parse(readFileSync(join(ref, language, 'resize.json')));
    assert.equal(records.length, 4);
    for (const record of records) {
      assert.equal(language, record.language);
      assert.deepEqual(
        record.stages.map((s) => s.field.height),
        [58, 138, 138, 102, 16, 16, 56, 58],
      );
      const run = record.stages.map((stage) => compare(record, stage));
      assert.equal(run[0].fieldSha256, run[7].fieldSha256, 'Reopening changed the field');
      assert.equal(run[1].fieldSha256, run[2].fieldSha256, 'Horizontal movement changed the field');
      results.push(...run);
    }
  }
  assert.equal(new Set(results.map((r) => r.name)).size, 64);
  writeFileSync(join(actual, 'comparison.json'), JSON.stringify(results, null, 2) + '\n');
  console.log('Verified edges, resize handles, text clipping and reopening in', results.length, 'fields');
  process.exitCode = 0;
} catch (error) {
  console.error(error);
  process.exitCode = 1;
} finally {
  rmSync(profile, { recursive: true, force: true });
  app.exit(process.exitCode);
}
