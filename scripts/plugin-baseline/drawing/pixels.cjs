// ../netcatty/node_modules/.bin/electron --force-color-profile=srgb scripts/plugin-baseline/drawing/pixels.cjs target/plugin-baseline/drawing130 [--dark]
// Decode original 2x captures using Electron's nativeImage in an isolated profile.
// All coordinates checked below are local to the measured surface.
const assert = require('node:assert/strict');
const { mkdtempSync, readFileSync, rmSync } = require('node:fs');
const { join, resolve } = require('node:path');
const { app, nativeImage } = require('electron');
const BACKGROUND = 0x102038,
  TRACE = 0x34d399,
  AREA = 0x1b5260,
  STAR = 0xfbbf24,
  FOCUS = 0xf43f5e;
const height = 172;
// The native test wheel is at viewport y=106, not the vertical center.
const anchorY = (img) => 106 - img.box.top / 2;

function read(path, width) {
  const image = nativeImage.createFromBuffer(readFileSync(path));
  const { width: stride, height: rows } = image.getSize();
  assert.equal(stride, width * 2, path);
  assert.equal(rows, 1520, path);
  const raw = image.toBitmap();
  const at = (x, y) => raw.readUInt32LE((y * stride + x) * 4) & 0xffffff;
  let left = stride,
    top = rows,
    right = 0,
    bottom = 0;
  for (let y = 0; y < rows; y++)
    for (let x = 0; x < stride; x++)
      if (at(x, y) === BACKGROUND) {
        left = Math.min(left, x);
        top = Math.min(top, y);
        right = Math.max(right, x + 1);
        bottom = Math.max(bottom, y + 1);
      }
  assert.equal(bottom - top, height * 2, 'surface height ' + path);
  assert.ok(right - left > 200, 'missing surface ' + path);
  const box = { left, top, right, bottom };
  const local = (x, y) => at(left + x, top + y);
  const pixels = Buffer.alloc((right - left) * (bottom - top) * 4);
  for (let y = top; y < bottom; y++)
    raw.copy(pixels, (y - top) * (right - left) * 4, (y * stride + left) * 4, (y * stride + right) * 4);
  return { box, pixels, width: (right - left) / 2, local };
}

// Sample the solid core rather than the anti-aliased contour. A one-pixel
// horizontal offset is enough to reach a point centre rounded by the GPU.
function near(img, x, y, color, r = 1) {
  for (let b = Math.floor(y * 2) - r; b <= Math.floor(y * 2) + r; b++)
    for (let a = Math.floor(x * 2) - r; a <= Math.floor(x * 2) + r; a++)
      if (a >= 0 && a < 2 * img.width && b >= 0 && b < 2 * height && img.local(a, b) === color) return true;
  return false;
}

function ink(img, x, y, w, h) {
  let n = 0;
  for (let j = y * 2; j < (y + h) * 2; j++)
    for (let i = x * 2; i < (x + w) * 2; i++) {
      const color = img.local(i, j);
      if (color >> 16 > 135 && ((color >> 8) & 255) > 135 && (color & 255) > 145) n++;
    }
  assert.ok(n > 8, 'missing axis label near ' + [x, y]);
}

function checkRidge(img, zoom) {
  const width = img.width;
  const anchor = (80 * (width / 2 - 26)) / (width - 40);
  const start = zoom === 2 ? anchor / 2 : 0;
  let samples = 0,
    hits = 0,
    filled = 0;
  for (let i = 0; i < 3072; i++) {
    const km = (i * 80) / 3071;
    const x = 26 + ((km - start) / 80) * zoom * (width - 40);
    if (x < 27 || x > width - 15) continue;
    const altitude = 56 + 18 * Math.sin(km * 0.3) + 9 * Math.sin(km * 1.5) + 3 * Math.cos(km * 26);
    const y = 147 - altitude * 1.39;
    samples++;
    if (near(img, x, y, TRACE, 2)) hits++;
    if (near(img, x, (y + 147) / 2, AREA, 1)) filled++;
  }
  assert.ok(hits > samples * 0.985, 'missing elevation stroke ' + [hits, samples]);
  assert.ok(filled > samples * 0.99, 'missing terrain fill ' + [filled, samples]);
  for (const y of [8, 42, 77, 112, 147]) ink(img, 0, y - 7, 24, 15);
  ink(img, 4, 150, 46, 20);
  ink(img, Math.floor(width / 2) - 18, 150, 48, 20);
  // Every column in the level strip above the baseline must be solid,
  // including vertical seams where the 2,048-point command splits.
  for (let x = 54; x < img.width * 2 - 30; x++)
    assert.equal(img.local(x, 280), AREA, 'area seam at device x ' + x);
  return { samples, hits, filled };
}

// Sample across the sky so a star, label or the cursor cannot choose the
// measured color. A flat fill, reversed gradient or solid equator must fail.
function checkSky(img) {
  let previous = 0;
  for (const y of [10, 46, 92, 126, 160]) {
    const reds = [];
    for (let x = 50; x < img.width * 2 - 50; x++) reds.push(img.local(x, y * 2) >>> 16);
    reds.sort((a, b) => a - b);
    const red = reds[Math.floor(reds.length / 2)];
    assert.ok(red >= previous + 6 && red <= 85, 'missing vertical sky gradient ' + red);
    previous = red;
  }
  let marks = 0, gaps = 0, periods = 0;
  for (let x = 8; x + 19 < img.width * 2 - 8; x += 20) {
    // 2x captures, six painted and four unpainted logical pixels.
    if (img.local(x + 5, height) === 0xc4d9fc) marks++;
    if (img.local(x + 15, height) !== 0xc4d9fc) gaps++;
    periods++;
  }
  assert.ok(marks > periods * 0.65 && gaps > periods * 0.95, 'bad dash pattern ' + [marks, gaps, periods]);
}

// The two compass badges below the map lean in opposite directions.
// Reject an unrotated background even if the text metadata is correct.
function checkBearings(img) {
  for (const [center, sign] of [[52, 1], [152, -1]]) {
    let area = 0, moment = 0, sumX = 0, sumY = 0;
    for (let x = center - 44; x < center + 44; x++) {
      for (let y = 0; y < 220; y++) {
        if (img.local(x, height * 2 + y) !== 0x285685) continue;
        area++;
        sumX += x;
        sumY += y;
        moment += x * y;
      }
    }
    assert.ok(area > 1800 && Math.abs(sumX / area - center) < 2, 'missing compass badge');
    assert.ok(sign * (moment / area - sumX * sumY / area ** 2) > 20, 'incorrect badge angle');
  }
}

function checkOrbit(img, zoom) {
  let seed = 17,
    samples = 0,
    hits = 0;
  const random = () => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed / 4294967296;
  };
  for (let i = 0; i < 4608; i++) {
    const x = ((random() - 0.5) * zoom + 0.5) * img.width;
    const y = (random() * height - anchorY(img)) * zoom + anchorY(img);
    if (x < 1 || y < 1 || x > img.width - 1 || y > height - 1) continue;
    samples++;
    if (near(img, x, y, STAR, 1)) hits++;
  }
  assert.ok(hits > samples * 0.99, 'missing star centres ' + [hits, samples]);
  ink(img, 7, 6, 17, 16);
  ink(img, Math.floor(img.width) - 19, 78, 15, 16);
  return { samples, hits };
}

function checkMarker(img, kind, expected) {
  let total = 0,
    left = Infinity,
    right = -Infinity,
    top = Infinity,
    bottom = -Infinity;
  for (let j = 0; j < height * 2; j++)
    for (let i = 0; i < img.width * 2; i++) {
      if (img.local(i, j) !== FOCUS) continue;
      total++;
      left = Math.min(left, i);
      right = Math.max(right, i);
      top = Math.min(top, j);
      bottom = Math.max(bottom, j);
    }
  if (!expected) {
    assert.equal(total, 0, 'stale hover');
    return;
  }
  assert.ok(total > 100, 'missing hover');
  const x = (left + right + 1) / 4,
    y = (top + bottom + 1) / 4;
  assert.ok(Math.abs(x - img.width / 2) < (kind === 'ridge' ? 1 : 12), 'wrong hover x ' + x);
  if (kind === 'orbit') {
    assert.ok(Math.abs(y - anchorY(img)) < 12, 'wrong hover y ' + y);
    assert.ok(bottom - top >= 48 && right - left >= 48, 'missing crosshair');
  } else assert.ok(bottom - top >= 274, 'missing vertical cursor');
  return { x, y, total };
}

function check(dir, kind, width, theme) {
  const frames = ['home', 'hover', 'zoom', 'reset'].map((stage) =>
    read(join(dir, [kind, stage, width, theme].join('-') + '.png'), width),
  );
  const [home, hover, zoom, reset] = frames;
  for (const frame of frames) assert.deepEqual(frame.box, home.box, 'surface shifted');
  if (kind === 'orbit') {
    checkSky(home);
    for (const frame of frames) checkBearings(frame);
  }
  const geometry = kind === 'ridge' ? checkRidge : checkOrbit;
  const initial = geometry(home, 1),
    enlarged = geometry(zoom, 2);
  for (const img of [home, zoom, reset]) checkMarker(img, kind, false);
  const pointer = checkMarker(hover, kind, true);
  assert.ok(reset.pixels.equals(home.pixels), 'reset did not restore the original surface');
  assert.ok(!zoom.pixels.equals(home.pixels), 'zoom had no visible effect');
  // Replay incorrect snapshots to ensure a stale layer cannot pass.
  assert.throws(() => checkMarker(home, kind, true), /missing hover/);
  assert.throws(() => checkMarker(hover, kind, false), /stale hover/);
  assert.throws(() => geometry(home, 2), /missing/);
  return { kind, width, theme, box: home.box, initial, enlarged, pointer };
}

const profile = mkdtempSync(join(resolve(__dirname, '../../../target'), '.drawing-check-'));
app.setPath('userData', profile);
app.dock?.hide();
let status = 1;
try {
  const dir = process.argv.slice(1).filter((a) => !a.startsWith('--'))[1];
  assert.ok(dir, 'Supply a GPUI capture directory');
  for (const kind of ['ridge', 'orbit']) {
    console.log(JSON.stringify(check(dir, kind, 760, 'light')));
    if (process.argv.includes('--dark')) console.log(JSON.stringify(check(dir, kind, 1100, 'dark')));
  }
  status = 0;
} catch (e) {
  console.error(e);
} finally {
  rmSync(profile, { recursive: true, force: true });
  app.exit(status);
}
