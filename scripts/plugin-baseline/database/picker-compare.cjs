#!/usr/bin/env node
// node picker-compare.cjs <picker-reference.*> <picker-native.*>
// All coordinates in the report are logical pixels. Measure the original
// artwork at 2x; no resampling or full-frame mean that could hide missing art.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const { join, resolve } = require('node:path');
const { spawnSync } = require('node:child_process');
const { createHash } = require('node:crypto');

const read = file => JSON.parse(fs.readFileSync(file));
const hash = data => createHash('sha256').update(data).digest('hex');
const files = ['02-connection-picker', '03-picker-2', '04-picker-3', '05-picker-4'];

function frame(file, width, digest) {
  const bytes = fs.readFileSync(file);
  if (digest) assert.equal(hash(bytes), digest);
  const image = require('electron').nativeImage.createFromBuffer(bytes);
  assert.deepEqual(image.getSize(), { width: width * 2, height: 1520 });
  return { data: image.toBitmap(), stride: width * 8, image };
}

function artwork(node, paths = []) {
  if (node.element === 'img' && node.attributes?.class?.split(' ').includes('ndb-engine-icon'))
    paths.push(node.attributes.src);
  for (const child of node.children || []) artwork(child, paths);
  return paths;
}

function bg(frame, x, y) {
  const i = Math.round(y * 2) * frame.stride + Math.round(x * 2) * 4;
  return frame.data.subarray(i, i + 3);
}

// Inspect padding clear of both the image and caption. A missing row or an
// unexpected wrap changes the top and/or bottom reflected in these runs.
function bounds(frame, tile) {
  const x = Math.round((tile.x + 4) * 2);
  const y = Math.round((tile.y + tile.height / 2) * 2);
  const pixel = (col, row) => frame.data.readUInt32LE(row * frame.stride + col * 4);
  const fill = pixel(x, y);
  let top = y, bottom = y + 1, left = x, right = Math.round((tile.x + tile.width - 4) * 2);
  while (top && pixel(x, top - 1) === fill) top--;
  while (bottom < 1520 && pixel(x, bottom) === fill) bottom++;
  while (left && pixel(left - 1, y) === fill) left--;
  while (right < frame.stride / 4 && pixel(right, y) === fill) right++;
  return [left / 2, top / 2, right / 2, bottom / 2];
}

function ink(frame, x, y, width, height, fill) {
  const { data, stride } = frame;
  let count = 0, total = 0, lines = 0, last = -10;
  for (let row = y; row < y + height; row++) {
    const before = count;
    for (let col = x; col < x + width; col++) {
      const start = row * stride + col * 4;
      let diff = 0;
      for (let c = 0; c < 3; c++) diff += Math.abs(data[start + c] - fill[c]);
      total += diff;
      if (diff > 80) count++;
    }
    if (count - before > 5) {
      if (row - last >= 5) lines++;
      last = row;
    }
  }
  return { count, total, lines };
}

function measure(a, b, { tile, image }) {
  const original = bounds(a, tile), paint = bounds(b, tile);
  const edges = paint.map((value, i) => value - original[i]);
  const x = Math.round(image.x * 2), y = Math.round(image.y * 2);
  const fill = frame => bg(frame, tile.x + 4, tile.y + tile.height / 2);
  const first = fill(a), second = fill(b);
  const art = ink(a, x, y, 52, 52, first);
  // Register to the tile, then search individual physical pixels to allow
  // for fractional layout. Keep the displacement as a separate failure.
  // A changed line count moves the icon on a centred single-line neighbour
  // but can leave the icon on the wrapped tile anchored to its top.
  const shifts = new Set();
  for (const base of [edges[1] + edges[3], edges[1] * 2]) {
    for (let i = -4; i <= 4; i++) shifts.add(base + i);
  }
  let best = Infinity, tx = 0, ty = 0;
  for (const dy of shifts) {
    for (let dx = -2; dx <= 2; dx++) {
      let diff = 0;
      for (let row = 0; row < 52 && diff < best; row++) {
        let i = (y + row) * a.stride + x * 4;
        let j = i + dy * a.stride + dx * 4;
        for (let end = i + 208; i < end; i += 4, j += 4) {
          for (let c = 0; c < 3; c++) diff += Math.abs(a.data[i + c] - b.data[j + c]);
        }
      }
      if (diff < best) { best = diff; tx = dx; ty = dy; }
    }
  }
  const actual = ink(b, x + tx, y + ty, 52, 52, second);
  const caption = (frame, rect, color, top) => {
    const left = (rect[0] + 4) * 2;
    return ink(frame, left, top, (rect[2] - 4) * 2 - left, (rect[3] - 2) * 2 - top, color);
  };
  const refText = caption(a, original, first, y + 56);
  const text = caption(b, paint, second, y + ty + 56);
  return { edges, dx: tx / 2, dy: ty / 2, error: best / art.total,
    refInk: art.count, ink: actual.count, refText: refText.count, text: text.count,
    refLines: refText.lines, lines: text.lines };
}

function failures(m) {
  const errors = [];
  if (m.edges.some(v => Math.abs(v) > 2)) errors.push('layout');
  if (Math.abs(m.dx) > 1 || Math.abs(m.dy) > 2) errors.push('offset');
  if (!Number.isFinite(m.error) || m.error > .16) errors.push('artwork');
  if (m.refInk < 10 || m.ink < m.refInk * .65 || m.ink > m.refInk * 1.4) errors.push('ink');
  if (m.refText < 30 || m.text < m.refText * .55 || m.text > m.refText * 1.65) errors.push('caption');
  if (m.lines !== m.refLines) errors.push('wrap');
  return errors;
}

function compare(reference, native) {
  const all = [];
  for (const locale of ['en', 'zh-CN']) {
    const dir = join(reference, locale, 'electron-database');
    const { records } = read(join(dir, 'electron.json'));
    assert.equal(records.length, 36);
    for (const width of [1100, 760]) for (const theme of ['light', 'dark']) {
      const suffix = '-' + width + '-' + theme + (locale === 'en' ? '' : '-' + locale);
      const buttons = read(join(native, locale, 'picker' + suffix + '.json'));
      const labels = new Set();
      assert.equal(buttons.length, 4);
      for (const [index, stage] of files.entries()) {
        const page = index + 1;
        const json = fs.readFileSync(join(reference, locale, 'database', theme, stage + '.json'));
        const paths = artwork(JSON.parse(json));
        const choices = buttons[index].filter(button => button.sources.some(p => p.startsWith('asset:assets/icons/')));
        assert.deepEqual(choices.map(c => c.sources), paths.map(p => [p]));
        assert.equal(paths.length, index === 3 ? 4 : 24);
        const covered = new Set();
        for (const position of ['top', 'bottom']) {
          const file = theme + '-' + width + '-' + stage + (position === 'top' ? '' : '-bottom') + '.png';
          const record = records.find(r => r.name === file);
          assert.equal(record.locale, locale);
          assert.equal(record.fixture, hash(json));
          const { body, tiles } = record.picker;
          assert.deepEqual(tiles.map(t => t.label), choices.map(c => c.label));
          const a = frame(join(dir, file), width, record.image);
          const b = frame(join(native, locale, 'database-picker-' + page + '-' + position + suffix + '.png'), width);
          let preview = false;
          for (const [n, entry] of tiles.entries()) {
            const { tile, image, label } = entry;
            if (tile.y < body.y || tile.y + tile.height > body.y + body.height) continue;
            assert.equal(image.width, 26);
            assert.equal(image.height, 26);
            covered.add(n);
            labels.add(label);
            const result = measure(a, b, entry);
            const errors = failures(result);
            all.push({ locale, width, theme, page, position, label, asset: paths[n], ...result, failures: errors });
            if (!preview && errors.length) {
              preview = true;
              const folder = join(native, 'differences', locale);
              fs.mkdirSync(folder, { recursive: true });
              const y = Math.max(0, Math.floor(tile.y * 2) - 20);
              const crop = { x: Math.floor(body.x * 2), y, width: Math.floor(body.width * 2),
                height: Math.min(1520 - y, Math.ceil(tile.height * 2) + 100) };
              for (const [name, img] of [['electron', a.image], ['gpui', b.image]]) {
                const dest = join(folder, [theme, width, page, position, name].join('-') + '.png');
                fs.writeFileSync(dest, img.crop(crop).toPNG());
              }
            }
          }
        }
        assert.equal(covered.size, paths.length, 'Some tiles never fit in either frame');
      }
      assert.equal(labels.size, 76);
    }
  }
  const bad = all.filter(m => m.failures.length);
  fs.writeFileSync(join(native, 'picker-comparison.json'), JSON.stringify(all, null, 2));
  console.log('76 engines checked across 8 configurations,', all.length, 'fully visible tiles,', bad.length, 'failures.');
  for (const key of ['dx','dy','error']) console.log(key, Math.max(...all.map(r => Math.abs(r[key]))));
  if (bad.length) throw Error('Inspect picker-comparison.json');
}

if (require.main === module || process.versions.electron) {
  const [reference, native] = process.argv.slice(2);
  assert(reference && native, 'Pass reference and native folders');
  if (process.versions.electron) {
    const { app } = require('electron');
    app.setPath('userData', process.env.NETCATTY_PICKER_PROFILE);
    app.dock?.hide();
    app.whenReady().then(() => compare(reference, native)).then(() => app.exit(0))
      .catch(e => { console.error(e); app.exit(1); });
  } else {
    const host = process.env.NETCATTY_HOST_ROOT || resolve(__dirname, '../../../../netcatty');
    const profile = fs.mkdtempSync(resolve(native, '.compare-'));
    try {
      const { ELECTRON_RUN_AS_NODE, ...env } = process.env;
      const electron = require(require.resolve('electron', { paths: [host] }));
      const result = spawnSync(electron, [__filename, resolve(reference), resolve(native), '--user-data-dir=' + profile],
        { stdio: 'inherit', timeout: 90000, env: { ...env, NETCATTY_PICKER_PROFILE: profile } });
      if (result.error) throw result.error;
      process.exitCode = result.status ?? 1;
    } finally { fs.rmSync(profile, { recursive: true, force: true }); }
  }
}
module.exports = { measure, failures };
