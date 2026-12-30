#!/usr/bin/env node
// Replay only the disconnected Monitor welcome screen. Use the original
// CSS, Portal renderer and pinned trees. Disposable copies stay under target.
// node scripts/plugin-baseline/splitter/check.mjs test-binary packages en-reference zh-reference
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdir, mkdtemp, readFile, rm, symlink, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { change } from '../db/workbench-reference.mjs';

const root = resolve(import.meta.dirname, '../../..');
const host = resolve(process.env.NETCATTY_HOST_ROOT || join(root, '../netcatty'));
const source = resolve(process.env.NETCATTY_MONITOR_SOURCE || join(root, 'target/v1-design/monitor'));
const renderer = join(host, 'scripts/plugin-react-baseline');
const [binary, packages, english, chinese] = process.argv.slice(2).map(p => resolve(p));
assert(chinese, 'Supply test binary, source packages folder, English and Chinese reference folders.');
const base = resolve(process.env.NETCATTY_BASELINE_OUT || join(root, 'target/plugin-baseline'));
await mkdir(base, { recursive: true });
const out = await mkdtemp(join(base, 'splitter.'));
console.log('Splitter evidence:', out);
const work = await mkdtemp(join(out, '.harness-'));
const hash = bytes => createHash('sha256').update(bytes).digest('hex');

function run(exe, args, env = {}) {
  const result = spawnSync(exe, args, {
    cwd: root, stdio: 'inherit', timeout: 120000,
    env: { ...process.env, TZ: 'UTC', NETCATTY_HOST_ROOT: host, NETCATTY_SOURCE_PACKAGES: packages,
      NETCATTY_BASELINE_EPOCH_MS: '1797681600000', SEED: '0', ...env },
  });
  if (result.error) throw result.error;
  assert.equal(result.status, 0, args[0]);
}

// Inside the isolated Electron page. Read the real box of the handle, not
// only the inline width requested by the component before flex layout.
function measure(content) {
  const handle = content.querySelector('.nm-split > [data-split-handle]');
  const stroke = handle.firstElementChild;
  const pseudo = getComputedStyle(handle, '::after');
  const box = n => {
    const { x, y, width, height } = n.getBoundingClientRect();
    return { x, y, width, height };
  };
  const values = () => ({
    handle: box(handle), stroke: box(stroke), requested: stroke.style.width,
    color: getComputedStyle(stroke).backgroundColor, cursor: getComputedStyle(handle).cursor,
    size: Number(handle.getAttribute('aria-valuenow')),
  });
  window.readSplitter = values;
  const hit = [];
  for (let x = 219; x <= 229; x++) {
    if (handle.contains(content.elementFromPoint(x, 380))) hit.push(x);
  }
  return { ...values(), hit, pseudo: { content: pseudo.content, left: pseudo.left, right: pseudo.right,
    width: pseudo.width, top: pseudo.top, bottom: pseudo.bottom } };
}

// Main process of the same local Electron runner. No SSH or OS automation.
async function exercise(wc, state, theme, width, png, output, assert, require) {
  const { nativeImage } = require('electron');
  const { readFileSync, writeFileSync } = require('node:fs');
  const { join } = require('node:path');
  const suffix = state.locale === 'en' ? '' : '-' + state.locale;
  const label = theme + '-' + width;
  const info = state.splitter;
  const initial = { x: 224, y: 0, width: 1, height: 760 };
  assert.deepEqual(info.handle, initial);
  assert.deepEqual(info.stroke, initial);
  assert.equal(info.cursor, 'col-resize');
  assert.deepEqual(info.pseudo, {
    content: '""', left: '-3px', right: '-3px', width: '7px', top: '0px', bottom: '0px',
  });
  assert.deepEqual(info.hit, [221, 222, 223, 224, 225, 226, 227]);

  const native = stage => readFileSync(join(output, 'monitor-' + stage + '-' + width + '-' + theme + suffix + '.png'));
  function strip(buffer) {
    const image = nativeImage.createFromBuffer(buffer);
    assert.deepEqual(image.getSize(), { width: width * 2, height: 1520 });
    // Four physical columns: the two-pixel stroke and its immediate neighbours.
    return image.crop({ x: 447, y: 0, width: 4, height: 1520 }).toBitmap();
  }
  const baseline = strip(png);
  const idleColor = baseline.readUInt32LE(4);
  function checkStroke(pixels, color, stage) {
    for (let y = 0; y < 1520; y++) {
      for (let i = 1; i <= 2; i++) {
        assert.equal(pixels.readUInt32LE(y * 16 + i * 4), color, label + ' ' + stage + ' row ' + y);
      }
    }
    for (const i of [0, 3]) {
      // Adjacent panel borders may match the idle stroke on isolated rows.
      // A whole matching column would mean at least half a pixel of overdraw.
      let matching = 0;
      for (let y = 0; y < 1520; y++) if (pixels.readUInt32LE(y * 16 + i * 4) === color) matching++;
      assert.ok(matching < 760, label + ' ' + stage + ' overdraw at ' + (447 + i));
    }
  }
  checkStroke(baseline, idleColor, 'reference');
  checkStroke(strip(native('home')), idleColor, 'home');
  const bad = Buffer.from(baseline);
  bad[1000] ^= 1;
  assert.throws(() => checkStroke(bad, idleColor, 'missing pixel'), /missing pixel/);
  for (let y = 0; y < 1520; y++) bad.writeUInt32LE(idleColor, y * 16 + 12);
  bad[1000] ^= 1;
  assert.throws(() => checkStroke(bad, idleColor, 'too wide'), /overdraw/);
  const tick = () => wc.executeJavaScript('new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done(window.readSplitter()))))');
  const move = async (x, action = 'mouseMove', down = false) => {
    wc.sendInputEvent({ type: action, button: 'left', x, y: 380, clickCount: 1,
      modifiers: down ? ['leftButtonDown'] : [] });
    return await tick();
  };
  info.probes = [];
  let hoverColor;
  // Re-enter outside the handle after each hidden viewport resize.
  await move(300);
  for (const x of [222, 220, 221, 224, 227, 228]) {
    const hover = await move(x);
    const active = info.hit.includes(x);
    assert.deepEqual(hover.stroke, initial, 'stroke at x=' + x);
    assert.equal(hover.requested, active ? '2px' : '1px', label + ' request at x=' + x);
    assert.equal(hover.color !== info.color, active, 'hover at x=' + x);
    if (x === 222) {
      wc.invalidate();
      await tick();
      const shot = (await wc.capturePage()).toPNG({ scaleFactor: 2 });
      writeFileSync(join(output, label + '-hover.png'), shot);
      const hovered = strip(shot);
      hoverColor = hovered.readUInt32LE(4);
      assert.notEqual(hoverColor, idleColor);
      checkStroke(hovered, hoverColor, 'hover reference');
      assert.throws(() => checkStroke(baseline, hoverColor, 'missing hover'), /missing hover/);
    }
    const color = active ? hoverColor : idleColor;
    checkStroke(strip(native('splitter-' + x)), color, 'x=' + x);
    await move(x, 'mouseDown');
    const dragged = await move(x + 40, 'mouseMove', true);
    const end = await move(x + 40, 'mouseUp');
    assert.equal(dragged.size, active ? 264 : 224, 'drag at x=' + x);
    assert.equal(end.size, dragged.size);
    info.probes.push({ x, hover, dragged: dragged.size, matchedNativeARGB: color.toString(16) });
    if (active) {
      await move(264);
      await move(264, 'mouseDown');
      await move(224, 'mouseMove', true);
      const restored = await move(224, 'mouseUp');
      assert.equal(restored.size, 224);
    }
    await move(300);
  }
  console.log(label, JSON.stringify({ hit: info.hit, hover: info.probes[0].hover }));
}

try {
  assert.equal(JSON.parse(await readFile(join(source, 'package.json'))).version, '0.2.6');
  const themeCss = hash(await readFile(join(source, 'src/style.css')));
  const testNames = ['original_monitor_drag', 'original_monitor_hover_uses_expanded_hit_area'];
  const list = spawnSync(binary, ['--list'], { encoding: 'utf8' });
  for (const name of testNames) assert.ok(list.stdout.includes('::' + name + ': test'), name);
  run(binary, ['--ignored', '--test-threads=1', '--nocapture', ...testNames]);
  const load = file => readFile(join(renderer, file), 'utf8');
  const build = change(await load('build.mjs'), "resolve(import.meta.dirname, '../..')", 'process.env.NETCATTY_HOST_ROOT');
  let surface = change(await load('surface.jsx'), '    theme: preset.id,', `
    splitter: (${measure.toString()})(content),
    theme: preset.id,`);
  surface = surface.replaceAll("'../../", "'" + host + '/');
  let capture = change(await load('capture.cjs'), "language === 'en' ? files : paired", 'paired.slice(0, 1)');
  capture = change(capture, '        records.push({ name,', `
        await (${exercise.toString()})(wc, state, theme, width, png, output, assert, require);
        records.push({ name,`);
  await symlink(join(host, 'node_modules'), join(work, 'node_modules'), 'dir');
  for (const [file, text] of Object.entries({ 'build.mjs': build, 'surface.jsx': surface, 'capture.cjs': capture }))
    await writeFile(join(work, file), text);
  for (const [locale, reference] of [['en', english], ['zh-CN', chinese]]) {
    const dir = join(out, locale);
    await mkdir(dir);
    const env = { NETCATTY_BASELINE_PLUGIN: 'monitor', NETCATTY_BASELINE_LOCALE: locale, NETCATTY_BASELINE_OUT: dir };
    const original = JSON.parse(await readFile(join(reference, 'electron-monitor/electron.json')));
    for (const theme of ['light', 'dark']) {
      const fixture = hash(await readFile(join(reference, 'monitor', theme, '01-welcome.json')));
      for (const width of ['1100', '760']) {
        const record = original.records.find(r => r.name === theme + '-' + width + '-01-welcome.png');
        assert.equal(record.locale, locale);
        assert.equal(record.fixture, fixture);
        run(binary, ['--ignored', 'native_plugin_viewport', '--test-threads=1'],
          { ...env, NETCATTY_BASELINE_WIDTH: width, NETCATTY_BASELINE_THEME: theme, NETCATTY_BASELINE_SPLITTER: '1' });
      }
    }
    run(process.env.NETCATTY_VITE_NODE || process.execPath,
      [join(work, 'build.mjs'), source, join(reference, 'monitor'), dir], env);
    const result = JSON.parse(await readFile(join(dir, 'electron.json')));
    assert.equal(result.css, original.css);
    assert.equal(result.records.length, 4);
    await writeFile(join(dir, 'inputs.json'), JSON.stringify({
      binary, monitor: hash(await readFile(join(packages, 'monitor.ncpkg'))), themeCss, reference,
    }, null, 2));
  }
} finally {
  await rm(work, { recursive: true, force: true });
}
