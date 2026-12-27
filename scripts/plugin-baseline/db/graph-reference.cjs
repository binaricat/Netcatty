// Invoked by graph-package.mjs, not by the plugin runtime.
const { app, BrowserWindow } = require('electron');
const { writeFileSync } = require('node:fs');
const { join } = require('node:path');
const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const keys = require('./graph-keyboard.cjs');
const keyboard = process.env.NETCATTY_GRAPH_KEYBOARD === '1';
const [work, out] = process.argv.slice(2);
app.setPath('userData', work);
app.commandLine.appendSwitch('force-device-scale-factor', '2');
app.commandLine.appendSwitch('force-color-profile', 'srgb');
app.dock?.hide();

async function run() {
  const win = new BrowserWindow({
    show: false, frame: false, width: 640, height: 368, useContentSize: true,
    webPreferences: { sandbox: true, nodeIntegration: false, contextIsolation: true, backgroundThrottling: false },
  });
  const wc = win.webContents;
  const errors = [];
  wc.setWindowOpenHandler(() => ({ action: 'deny' }));
  wc.on('will-navigate', event => event.preventDefault());
  wc.on('console-message', event => {
    if (event.level === 'error') errors.push(event.message.slice(0, 300));
  });
  const records = [];
  async function capture(view, state, theme, locale) {
    // The DOM may already report the fitted coordinates while capturePage
    // still returns the first (unfitted) surface. Wait for compositor
    // confirmation at the three solid red disc centers, never for GPUI.
    let shot;
    for (let attempt = 0; attempt < 8; attempt++) {
      shot = await wc.capturePage();
      const pixels = shot.toBitmap({ scaleFactor: 2 });
      const painted = state.nodes.every(({ rect }) => {
        const offset = 4 * (Math.floor(2 * rect.y + rect.height) * 1280 + Math.floor(2 * rect.x + rect.width));
        return pixels[offset + 2] - Math.max(pixels[offset], pixels[offset + 1]) > 65;
      });
      if (painted) break;
      assert.ok(attempt < 7, 'Electron did not paint the measured node centers');
      await wc.executeJavaScript('new Promise(resolve => requestAnimationFrame(() => resolve(true)))');
    }
    const bytes = shot.toPNG({ scaleFactor: 2 });
    assert.equal(bytes.readUInt32BE(16), 1280);
    assert.equal(bytes.readUInt32BE(20), 736);
    const file = `graph-${view}640-${theme}-${locale}.png`;
    writeFileSync(join(out, file), bytes);
    records.push({ file, image: createHash('sha256').update(bytes).digest('hex'), ...state });
    console.log(file, state.zoom, state.trace ?? state.world);
  }
  try {
    await win.loadFile(join(work, 'index.html'));
    for (const locale of ['en', 'zh-CN']) {
      for (const theme of ['dark', 'light']) {
        for (const view of ['', 'zoom-', 'selected-']) {
          const zoomIn = view === 'zoom-';
          const selected = view === 'selected-';
          const state = await wc.executeJavaScript(`window.renderGraph('${theme}', '${locale}', ${zoomIn}, ${selected})`);
          assert.deepEqual(errors, []);
          assert.equal(state.zoom, zoomIn ? '104%' : '87%');
          assert.equal(state.stage.width, 640);
          assert.equal(state.stage.height, 368);
          assert.equal(state.stage.x, 0);
          assert.equal(state.stage.y, 0);
          assert.equal(state.label, locale === 'en' ? 'Graph result canvas' : '图查询结果画布');
          assert.deepEqual(state.controls.slice(-2).map(item => item.text),
            locale === 'en' ? ['Fit', 'Layout'] : ['适配', '布局']);
          assert.deepEqual(state.nodes.map(node => node.text), ['A', 'B', 'C']);
          assert.equal(state.edges.length, 2);
          assert.equal(state.selection, selected ? 'A' : null);
          assert.deepEqual(state.labels.map(label => label.text), selected ? ['LINK', 'LINK'] : []);
          for (const label of state.labels) {
            assert(Number.isFinite(label.angle) && Math.abs(label.angle) <= 90);
            assert(label.rect.width > 0 && label.rect.height > 0);
          }
          for (const item of [...state.edges, ...state.nodes]) {
            assert(item.rect.width > 0 && item.rect.height > 0);
            assert(item.rect.x >= 0 && item.rect.right <= 640 && item.rect.y >= 0 && item.rect.bottom <= 368);
          }
          await capture(view, state, theme, locale);
          if (selected && process.env.NETCATTY_GRAPH_SELECTION === '1') {
            const selection = await require('./graph-selection.cjs')(wc, state);
            writeFileSync(join(out, `selection-${theme}-${locale}.json`), JSON.stringify(selection));
          }
        }
        if (keyboard) {
          await keys.replay(wc, theme, locale, (stage, state) => capture(stage + '-', state, theme, locale));
          assert.deepEqual(errors, []);
        }
      }
    }
    assert.equal(new Set(records.map(record => record.image)).size, 12 + (keyboard ? 4 * keys.stages.length : 0));
    writeFileSync(join(out, 'electron.json'), JSON.stringify({ electron: process.versions.electron, records }, null, 2));
  } finally {
    win.destroy();
  }
}
app.whenReady().then(run).then(() => app.exit(0), error => {
  console.error(error);
  app.exit(1);
});
