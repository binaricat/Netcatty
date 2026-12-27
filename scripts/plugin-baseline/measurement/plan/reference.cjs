const { app, BrowserWindow, nativeImage } = require('electron');
const { join } = require('node:path');
const { readFileSync, writeFileSync } = require('node:fs');
const assert = require('node:assert/strict');
const { widths, themes, states, scan, compare } = require('./score.cjs');

const out = process.argv.at(-1);
const dir = join(out, 'electron');
app.setPath('userData', join(dir, 'profile'));
app.setPath('sessionData', join(dir, 'profile'));
app.dock?.hide();

app.whenReady().then(async () => {
  const win = new BrowserWindow({
    width: 760, height: 760, useContentSize: true, show: false,
    webPreferences: { partition: 'offline-plan', sandbox: true, nodeIntegration: false, contextIsolation: true, backgroundThrottling: false },
  });
  const samples = [];
  try {
    await win.loadFile(join(dir, 'index.html'));
    for (const state of states) {
      if (state === 'dialog') await win.webContents.executeJavaScript("document.querySelector('[title=Swap]').click()");
      const rects = await win.webContents.executeJavaScript(`(async () => {
        const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
        await frame();
        await document.fonts.ready;
        await frame();
        return Array.from(document.querySelectorAll('.ndb-explain-scroll'), sample => ({
          width: sample.getBoundingClientRect().width,
          rows: Array.from(sample.querySelectorAll('.ndb-explain-card'), el => ({
            rect: el.getBoundingClientRect().toJSON(),
            labels: Array.from(el.querySelectorAll('.ndb-explain-type, .ndb-explain-cost-wrap > span:last-child, .ndb-explain-metric'),
              label => ({ text: label.textContent, rect: label.getBoundingClientRect().toJSON() })),
            bar: el.querySelector('.ndb-explain-cost-bar')?.getBoundingClientRect().toJSON(),
            fill: el.querySelector('.ndb-explain-cost-fill')?.getBoundingClientRect().toJSON(),
          })),
        }));
      })()`);
      assert.deepEqual(rects.map(r => r.width), widths);
      const changed = state === 'dialog';
      for (const {rows} of rects) {
        assert.deepEqual(rows.map(row => row.labels.map(label => label.text)), [
          ['Sort', '100%', changed ? 'cost 10000000000.0' : 'cost 100.0',
            changed ? 'est 123456789' : 'est 42', 'actual 35', '1.88 ms'],
          ['Heap Scan', changed ? '59%' : '24%', changed ? 'cost 5900000000.0' : 'cost 24.0'],
          ['Hash Join', changed ? '60%' : '25%', changed ? 'cost 6000000000.0' : 'cost 25.0', 'est 123456789'],
          changed ? ['Index Scan'] : ['Index Scan', '0%', 'cost 0.0'],
          ['Result', 'actual 8'],
        ]);
      }

      writeFileSync(join(dir, state + '.json'), JSON.stringify(rects, null, 2));
      const png = (await win.webContents.capturePage()).toPNG();
      writeFileSync(join(dir, state + '.png'), png);
      const reference = scan(nativeImage.createFromBuffer(png), rects);
      for (const theme of themes) {
        const path = join(out, 'native', theme, 'typography-' + state + '-760-' + theme + '.png');
        const observed = scan(nativeImage.createFromBuffer(readFileSync(path)), rects);
        samples.push(...compare(reference, observed, state, theme));
      }
    }
    const failures = samples.filter(s => s.errors.length);
    const summary = widths.map(width => {
      const rows = samples.filter(s => s.width === width);
      const stats = { width, cards: rows.length, labels: 0, failures: 0 };
      for (const row of rows) {
        stats.failures += Number(row.errors.length > 0);
        stats.labels += row.reference.labels.length;
        for (const [key, value] of Object.entries(row.delta)) stats[key] = Math.max(stats[key] ?? 0, value);
      }
      return stats;
    });
    writeFileSync(join(out, 'comparison.json'), JSON.stringify({summary, samples}, null, 2));
    console.table(summary);
    assert.equal(failures.length, 0, 'Query plan geometry regression. See ' + join(out, 'comparison.json'));
  } finally {
    win.destroy();
  }
  app.quit();
}).catch(error => {
  console.error(error);
  app.exit(1);
});
