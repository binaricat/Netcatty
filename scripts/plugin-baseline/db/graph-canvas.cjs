#!/usr/bin/env node
// node scripts/plugin-baseline/db/graph-canvas.cjs [path-to-original-database]
// Offline, hidden Electron window. The only inputs are the original component,
// styles, and synthetic graph data. Never writes to the original source tree.
const { spawnSync } = require('node:child_process');
const { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } = require('node:fs');
const { createRequire } = require('node:module');
const { resolve, join } = require('node:path');

function run() {
  const root = resolve(__dirname, '../../..');
  const source = resolve(process.argv[2] || join(root, 'target/v1-design/database'));
  const host = createRequire(resolve(process.env.NETCATTY_HOST_ROOT || join(root, '../netcatty'), 'package.json'));
  const parent = join(root, 'target/plugin-baseline');
  mkdirSync(parent, { recursive: true });
  const scratch = mkdtempSync(join(parent, 'graph-canvas.'));
  try {
    host('esbuild').buildSync({
      entryPoints: [join(__dirname, 'graph-browser.jsx')],
      outfile: join(scratch, 'probe.js'),
      bundle: true,
      alias: { 'v1-source': join(source, 'src') },
      nodePaths: [join(source, 'node_modules')],
      define: { 'process.env.NODE_ENV': '"development"' },
    });
    const html = readFileSync(join(source, 'scripts/graph-canvas-smoke.html'), 'utf8');
    const theme = html.match(/<style>[\s\S]*?<\/style>/)?.[0];
    if (!theme) throw new Error('Missing original smoke theme');
    writeFileSync(join(scratch, 'index.html'), `<!doctype html>
      <meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'">
      ${theme}
      <link rel="stylesheet" href="./probe.css">
      <div id="fixture" class="ndb-workbench" data-theme="dark" style="position:absolute;left:97px;top:53px"></div>
      <script src="./probe.js"></script>`);
    const child = spawnSync(host('electron'), [__filename, scratch], {
      timeout: 30000, stdio: 'inherit', env: { ...process.env, ELECTRON_RUN_AS_NODE: '' },
    });
    if (child.error) throw child.error;
    if (child.status !== 0) throw new Error('Graph canvas checks failed');
  } finally {
    rmSync(scratch, { recursive: true, force: true, maxRetries: 3 });
  }
}

async function checkInElectron() {
  const { app, BrowserWindow } = require('electron');
  const scratch = process.argv[2];
  app.setPath('userData', scratch);
  app.dock?.hide();
  await app.whenReady();
  const win = new BrowserWindow({
    width: 1120, height: 760, show: false,
    webPreferences: { sandbox: true, nodeIntegration: false, contextIsolation: true, backgroundThrottling: false },
  });
  const errors = [];
  win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
  win.webContents.on('will-navigate', event => event.preventDefault());
  win.webContents.on('console-message', event => {
    if (event.level === 'error') errors.push(event.message.slice(0, 300));
  });
  try {
    await win.loadFile(join(scratch, 'index.html'));
    const result = await win.webContents.executeJavaScript('window.checkGraph()');
    if (errors.length) throw new Error(errors.join('\n'));
    console.log(JSON.stringify(result, null, 2));
  } finally {
    win.destroy();
  }
}

if (process.versions.electron) {
  checkInElectron().then(() => require('electron').app.exit(0), (error) => {
    console.error(error);
    require('electron').app.exit(1);
  });
} else {
  run();
}
