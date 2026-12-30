const { app, BrowserWindow, nativeImage } = require('electron');
const { join } = require('node:path');
const { readFileSync, writeFileSync } = require('node:fs');
const assert = require('node:assert/strict');
const { scan, compare, widths, themes, states } = require('./score.cjs');

const { scanCells, compareCells } = require('./edges.cjs');
const out = process.argv.at(-1);
const dir = join(out, 'electron');
app.setPath('userData', join(dir, 'profile'));
app.setPath('sessionData', join(dir, 'profile'));
app.dock?.hide();

app.whenReady().then(async () => {
  const win = new BrowserWindow({
    width: 760, height: 760, useContentSize: true, show: false,
    webPreferences: { partition: 'offline-table', sandbox: true, nodeIntegration: false, contextIsolation: true, backgroundThrottling: false },
  });
  const frames = { electron: {}, light: {}, dark: {} };
  const cells = [];
  try {
    await win.loadFile(join(dir, 'index.html'));
    for (const state of states) {
      if (state === 'dialog') await win.webContents.executeJavaScript("document.querySelector('[title=Swap]').click()");
      const rects = await win.webContents.executeJavaScript(`(async () => {
        const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
        await frame();
        await document.fonts.ready;
        await frame();
        return Array.from(document.querySelectorAll('.sample'), sample => ({
          width: sample.getBoundingClientRect().width,
          label: sample.querySelector('.ndb-type-chip').textContent,
          rows: Array.from(sample.querySelectorAll('tr'), row => Array.from(row.children, cell => cell.getBoundingClientRect().toJSON())),
        }));
      })()`);
      assert.deepEqual(rects.map(r => r.width), widths);
      for (const r of rects) assert.equal(r.label, state === 'home' ? 'string' : 'boolean');
      writeFileSync(join(dir, state + '.json'), JSON.stringify(rects, null, 2));
      const png = (await win.webContents.capturePage()).toPNG();
      writeFileSync(join(dir, state + '.png'), png);
      const reference = nativeImage.createFromBuffer(png);
      frames.electron[state] = scan(reference);
      const ref = scanCells(reference, rects);
      for (const theme of themes) {
        const path = join(out, 'native', theme, 'typography-' + state + '-760-' + theme + '.png');
        const native = nativeImage.createFromBuffer(readFileSync(path));
        frames[theme][state] = scan(native);
        const observed = scanCells(native, rects);
        widths.forEach((width, i) => cells.push({
          theme, state, width, ref: ref[i], observed: observed[i], delta: compareCells(ref[i], observed[i]),
        }));
      }
    }
    const maxDx = process.env.NETCATTY_TABLE_MAX_DX;
    const result = compare(frames, cells, maxDx === undefined ? undefined : Number(maxDx));
    writeFileSync(join(out, 'cells.json'), JSON.stringify(cells, null, 2));
    writeFileSync(join(out, 'comparison.json'), JSON.stringify(result, null, 2));
    console.table(result.summary);
    assert.equal(result.failures.length, 0, 'Table measurement regression. See ' + join(out, 'comparison.json'));
  } finally {
    win.destroy();
  }
  app.quit();
}).catch(error => {
  console.error(error);
  app.exit(1);
});
