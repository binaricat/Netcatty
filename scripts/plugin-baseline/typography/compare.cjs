const { app, BrowserWindow, nativeImage } = require('electron');
const assert = require('node:assert/strict');
const { readFileSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');
const checkboxes = require('./checkboxes.cjs');
const out = process.argv[2];
app.setPath('userData', join(out, 'profile'));
app.commandLine.appendSwitch('force-device-scale-factor', '2');
app.commandLine.appendSwitch('force-color-profile', 'srgb');
app.dock?.hide();

// All coordinates below are physical pixels at 2x.
function pixels(bytes) {
  const image = nativeImage.createFromBuffer(bytes);
  assert.deepEqual(image.getSize(), { width: 1520, height: 1520 });
  return image.toBitmap();
}

function measure(data) {
  const band = [1520, 1520, -1, -1];
  const markers = [1520, 1520];
  let strike = 0;
  let photoWidth = 0;
  let ink = 0;
  let buttonLeft = 1520;
  let skew = 0;
  for (let y = 0; y < 584; y++) {
    let run = 0;
    for (let x = 0; x < 1520; x++) {
      const i = (y * 1520 + x) * 4;
      const b = data[i], g = data[i + 1], r = data[i + 2];
      if (y < 224 && r > 220 && g < 80 && b < 120) {
        band[0] = Math.min(x, band[0]);
        band[1] = Math.min(y, band[1]);
        band[2] = Math.max(x, band[2]);
        band[3] = Math.max(y, band[3]);
      }
      if (y >= 368 && r < 60 && g > 155 && b < 110) {
        const row = y < 440 ? 0 : 1;
        markers[row] = Math.min(markers[row], x);
      }
      if (y === 32 && x === photoWidth && b > 140 && g < 110 && r < 50) photoWidth++;
      const black = Math.max(r, g, b) < 128;
      if (black && y >= 512) buttonLeft = Math.min(buttonLeft, x);
      if (black && y >= 224 && y < 296) {
        ink++;
        // A slanted glyph shifts dark pixels towards the right at the top.
        if (x < 32) skew += (260 - y) * (x - 16);
      }
      run = black && y >= 296 && y < 368 ? run + 1 : 0;
      strike = Math.max(strike, run);
    }
  }
  assert(ink > 400 && strike > 0 && markers.every(x => x > 100 && x < 300));
  let inputRight = -1;
  for (let y = 656; y < 720; y++) {
    for (let x = 0; x < 560; x++) {
      if (data[(y * 1520 + x) * 4 + 1] < 167) inputRight = Math.max(x, inputRight);
    }
  }
  let searchRight = -1;
  for (let y = 720; y < 784; y++) {
    for (let x = 0; x < 560; x++) {
      if (data[(y * 1520 + x) * 4 + 1] < 167) searchRight = Math.max(x, searchRight);
    }
  }
  let fieldEdge = -1;
  for (let x = 0; x < 600; x++) {
    const i = (816 * 1520 + x) * 4;
    if (data[i + 2] < 50 && data[i + 1] > 160 && data[i] < 110) {
      fieldEdge = x;
      break;
    }
  }
  const fill = [1520, 1520, -1, -1];
  for (let y = 848; y < 940; y++) {
    for (let x = 0; x < 600; x++) {
      const i = (y * 1520 + x) * 4;
      if (data[i + 2] < 50 && data[i + 1] > 150 && data[i] < 120) {
        fill[0] = Math.min(fill[0], x);
        fill[1] = Math.min(fill[1], y);
        fill[2] = Math.max(fill[2], x);
        fill[3] = Math.max(fill[3], y);
      }
    }
  }
  const table = [];
  for (let y = 896; y < 1040; y++) {
    const ranges = [];
    let start = -1;
    for (let x = 0; x < 660; x++) {
      const i = (y * 1520 + x) * 4;
      const painted = data[i] > 150 && data[i + 1] < 80 && data[i + 2] > 140;
      if (painted && start < 0) start = x;
      if (!painted && start >= 0) { ranges.push([start, x]); start = -1; }
    }
    if (!ranges.length) continue;
    const prev = table.at(-1);
    if (prev && prev[1] === y && JSON.stringify(prev[2]) === JSON.stringify(ranges)) prev[1]++;
    else table.push([y, y + 1, ranges]);
  }
  return { table, fill, band, fieldEdge, inputRight, searchRight, buttonLeft, photoWidth, markers, strike, ink, skew };
}

async function compare() {
  const report = JSON.parse(readFileSync(join(out, 'typography.ncpkg.diagnostics.json'), 'utf8'));
  assert.deepEqual(report.diagnostics, []);
  assert.deepEqual(report.checkedLengths.map(({key, unit}) => [key, unit]),
    [['paddingLeft', 'px'], ['width', '%'], ['height', 'px']]);
  const win = new BrowserWindow({
    show: false, frame: false, width: 760, height: 760, useContentSize: true,
    webPreferences: { sandbox: true, nodeIntegration: false, contextIsolation: true, backgroundThrottling: false },
  });
  const wc = win.webContents;
  const results = {};
  const controls = {};
  try {
    await win.loadFile(join(out, 'index.html'));
    for (const stage of ['home', 'dialog']) {
      const state = await wc.executeJavaScript(`(async () => {
        const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
        await frame();
        if ('${stage}' === 'dialog') document.querySelector('button').click();
        await document.fonts.ready;
        await frame();
        await frame();
        return document.querySelector('section > span').textContent;
      })()`);
      assert.equal(state, stage === 'home' ? 'Ready' : 'Updated');
      let light;
      for (const scheme of ['dark', 'light']) {
        const rects = await wc.executeJavaScript(`(async () => {
          document.documentElement.style.colorScheme = '${scheme}';
          await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
          return Array.from(document.querySelectorAll('.checks input'), input => {
            const { x, y, width } = input.getBoundingClientRect();
            return { x: x * 2, y: y * 2, size: width * 2, disabled: input.disabled };
          });
        })()`);
        const bytes = (await wc.capturePage()).toPNG({ scaleFactor: 2 });
        const suffix = scheme === 'dark' ? '-dark' : '';
        writeFileSync(join(out, 'electron-' + stage + suffix + '.png'), bytes);
        const native = readFileSync(join(out, 'typography-' + stage + '-760-' + scheme + '.png'));
        const pair = [pixels(bytes), pixels(native)];
        controls[stage + '-' + scheme] = checkboxes(...pair, rects);
        if (scheme === 'light') light = pair;
      }
      const [a, b] = light;
      results[stage] = { electron: measure(a), gpui: measure(b) };
      // Keep an unthresholded difference image for visual review as well.
      for (let i = 0; i < a.length; i++) {
        a[i] = i % 4 === 3 ? 255 : Math.abs(a[i] - b[i]);
      }
      const diff = nativeImage.createFromBitmap(a, { width: 1520, height: 1520 });
      writeFileSync(join(out, 'diff-' + stage + '.png'), diff.toPNG());
    }
  } finally {
    win.destroy();
  }
  writeFileSync(join(out, 'checks.json'), JSON.stringify(controls, null, 2));
  writeFileSync(join(out, 'readings.json'), JSON.stringify(results, null, 2));
  checkboxes.verify(controls);
  console.log(JSON.stringify(results));
  for (const engine of ['electron', 'gpui']) {
    const before = results.home[engine], after = results.dialog[engine];
    assert.deepEqual(before.table, [
      [910, 934, [[8, 208], [216, 416], [424, 624]]],
      [948, 972, [[8, 416], [424, 624]]],
      [986, 1010, [[8, 624]]],
    ], engine);
    assert.deepEqual(after.table, [[896, 968, [[0, 600]]]], engine);
    assert.deepEqual(before.fill, [36, 848, 195, 859], engine);
    assert.deepEqual(after.fill, [108, 848, 427, 883], engine);
    assert.deepEqual(before.band, [0, 80, 1519, 143]);
    assert.deepEqual(after.band, [512, 0, 1007, 63]);
    assert.equal(before.fieldEdge, 504, engine + ' must preserve a fixed field inside a plain flex item');
    assert.equal(after.fieldEdge, 416, engine + ' must respect an explicit zero minimum');
    assert.equal(before.photoWidth, 368, engine + " must keep all four occupied tracks");
    assert.equal(after.photoWidth, 496, engine + " must collapse the empty fourth track");
    assert.equal(before.markers[0], before.markers[1]);
    assert(after.markers[0] + 20 < after.markers[1]);
    assert(before.strike > 180 && after.strike < 40);
    assert(before.skew > 0 && after.skew < 0);
  }
  for (const { electron, gpui } of Object.values(results)) {
    assert(electron.markers.every((x, i) => Math.abs(x - gpui.markers[i]) <= 1));
    assert(electron.buttonLeft > 40 && Math.abs(electron.buttonLeft - gpui.buttonLeft) <= 2);
    assert.equal(electron.strike, gpui.strike);
    assert(electron.searchRight > 300 && Math.abs(electron.searchRight - gpui.searchRight) <= 2,
      'Search placeholder clips at the wrong edge');
    assert(electron.inputRight > 200 && Math.abs(electron.inputRight - gpui.inputRight) <= 2,
      'Default control font differs on placeholder or value');
  }
}
app.whenReady().then(compare).then(() => app.exit(0), error => {
  console.error(error);
  app.exit(1);
});
