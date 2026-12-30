// V1 offline SQLite sample at scale 2. Run from the GPUI repo:
// ../netcatty/node_modules/.bin/electron --force-color-profile=srgb scripts/plugin-baseline/db/toast-ink.cjs REFERENCE ACTUAL [--strict-position]
// REFERENCE and ACTUAL are the two run roots containing en/ and zh-CN/.
// The exported check also accepts the raw BGRA bitmaps used by compare.cjs.
const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const { mkdtempSync, readFileSync, rmSync } = require('node:fs');
const { join, resolve } = require('node:path');

const success = 0x10b981; // V1 --plugin-ok
const diameter = 12;
const rgb = (bitmap, stride, x, y) => bitmap.readUInt32LE((y * stride + x) * 4) & 0xffffff;
function distance(a, b) {
  return (
    ((a >> 16) - (b >> 16)) ** 2 + (((a >> 8) & 255) - ((b >> 8) & 255)) ** 2 + ((a & 255) - (b & 255)) ** 2
  );
}

function measure(bitmap, width, name) {
  const stride = width * 2;
  assert.equal(bitmap.length, stride * 1520 * 4, 'Wrong capture size in ' + name);
  const at = (x, y) => rgb(bitmap, stride, x, y);
  // Find the actual solid rectangle. Do not assume a text width, or search
  // the whole screenshot for green (there are other connection indicators).
  const right = stride - 2 * 16;
  const bottom = 2 * (760 - 38);
  const edge = at(right - 1, bottom - 1);
  let left = right,
    top = bottom;
  while (left > 0 && at(left - 1, bottom - 1) === edge) left--;
  while (top > 0 && at(right - 1, top - 1) === edge) top--;
  assert(
    right - left > 64 && right - left <= 2 * 380 && bottom - top === 70,
    'Missing or misaligned toast in ' + name,
  );

  // Padding 12px, 1px border and a 3px radius. The dot is centered on
  // the cross-axis, independent of the localized label.
  const x = left + 2 * (1 + 12 + 3);
  const y = (top + bottom) / 2;
  const bg = at(left + 8, y);
  assert(at(left, y) === edge && edge !== bg && bg !== success, 'Invalid toast frame in ' + name);
  const color = at(x, y);
  assert.equal(color, success, 'Missing or wrong success dot color in ' + name);
  let area = 0;
  // Interior colors must match exactly. Antialiasing at the circular
  // boundary differs between engines. Compare the half-coverage silhouette
  // and its blank surround, rejecting square fills, extra dots and shifts.
  for (let dy = -16; dy < 16; dy++) {
    for (let dx = -16; dx < 16; dx++) {
      const pixel = at(x + dx, y + dy);
      const r2 = (dx + 0.5) ** 2 + (dy + 0.5) ** 2;
      const filled = distance(pixel, success) < distance(pixel, bg);
      if (filled) area++;
      if (
        filled !== r2 < (diameter / 2) ** 2 ||
        (r2 <= 25 && pixel !== success) ||
        (r2 >= 49 && pixel !== bg)
      ) {
        assert.fail('Wrong dot position, shape or fill in ' + name + ' at ' + [x + dx, y + dy]);
      }
    }
  }
  return { x, y, diameter, area, color: '#' + color.toString(16) };
}

function checkToastInk(ref, seen, width, name) {
  const reference = measure(ref, width, 'Electron ' + name);
  const actual = measure(seen, width, 'GPUI ' + name);
  const dx = actual.x - reference.x;
  const dy = actual.y - reference.y;
  // An intrinsically sized toast can round its left edge differently by
  // one device pixel. Record that delta even when the dot is placed correctly.
  assert(Math.abs(dx) <= 1 && dy === 0, 'Toast shifted by ' + [dx, dy] + ' device pixels in ' + name);
  // Keep the residual antialiasing difference visible, even for circles
  // whose centers, silhouette and interior colors agree.
  let differentPixels = 0,
    maxChannelDelta = 0;
  for (let row = -6; row < 6; row++) {
    for (let col = -6; col < 6; col++) {
      const a = rgb(ref, width * 2, reference.x + col, reference.y + row);
      const b = rgb(seen, width * 2, actual.x + col, actual.y + row);
      if (a !== b) differentPixels++;
      for (const shift of [0, 8, 16]) {
        const delta = Math.abs(((a >> shift) & 255) - ((b >> shift) & 255));
        maxChannelDelta = Math.max(maxChannelDelta, delta);
      }
    }
  }
  return { reference, actual, dx, dy, differentPixels, maxChannelDelta };
}
module.exports = { checkToastInk };

function read(nativeImage, file, record) {
  const bytes = readFileSync(file);
  assert.equal(createHash('sha256').update(bytes).digest('hex'), record.image, 'Changed screenshot ' + file);
  const image = nativeImage.createFromBuffer(bytes);
  assert.deepEqual(image.getSize(), { width: record.width * 2, height: 1520 }, file);
  return image.toBitmap();
}

function compare(nativeImage, reference, actual) {
  const manifest = (dir, name) => JSON.parse(readFileSync(join(dir, name), 'utf8')).records;
  const results = [];
  for (const locale of ['en', 'zh-CN']) {
    const ref = join(reference, locale, 'electron-database');
    const seen = join(actual, locale);
    const original = manifest(ref, 'electron.json');
    const captures = manifest(seen, 'gpui.json');
    for (const [stage, source] of [
      ['connected', '03-sqlite-connected'],
      ['query', '03b-query-ready'],
    ]) {
      for (const width of [760, 1100]) {
        for (const theme of ['light', 'dark']) {
          const file = theme + '-' + width + '-' + source + '.png';
          const name =
            'database-' + stage + '-' + width + '-' + theme + (locale === 'en' ? '' : '-' + locale) + '.png';
          const expected = original.find((r) => r.name === file);
          const capture = captures.find((r) => r.name === name);
          assert(
            expected && capture && capture.reference === 'electron-database/' + file,
            'Missing pair for ' + name,
          );
          for (const record of [expected, capture]) {
            assert.equal(record.locale, locale);
            assert.equal(record.width, width);
            assert.equal(record.height, 760);
            assert.equal(record.scale, 2);
            assert.equal(record.theme, theme === 'light' ? 'snow' : 'midnight');
          }
          const a = read(nativeImage, join(ref, file), expected);
          const b = read(nativeImage, join(seen, name), capture);
          results.push({ name, ...checkToastInk(a, b, width, name) });
        }
      }
    }
  }
  return results;
}

if (process.argv.slice(1).some((arg) => resolve(arg) === __filename)) {
  const { app, nativeImage } = require('electron');
  const args = process.argv.slice(1).filter((a) => !a.startsWith('--'));
  const [, reference, actual] = args;
  assert(args.length === 3, 'Supply reference and native capture roots');
  const profile = mkdtempSync(join(resolve(__dirname, '../../../target'), '.toast-check-'));
  app.setPath('userData', profile);
  app.dock?.hide();
  // Decode locally before Chromium starts its window, GPU and storage
  // services. Late shutdown writes otherwise recreate the removed profile.
  let status = 2;
  try {
    const results = compare(nativeImage, resolve(reference), resolve(actual));
    const shifted = results.filter((r) => r.dx || r.dy).length;
    console.log(JSON.stringify({ pairs: results.length, shifted, results }, null, 2));
    status = shifted && process.argv.includes('--strict-position') ? 1 : 0;
  } catch (err) {
    console.error(err);
  } finally {
    rmSync(profile, { recursive: true, force: true });
    app.exit(status);
  }
}
