// Exercise the production busy-close bridge with a Linux Electron window and real keyboard input.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const { createRequire } = require('node:module');
const { execFile, execFileSync } = require('node:child_process');
const { promisify } = require('node:util');
const xdo = (...args) => promisify(execFile)('xdotool', args).then(({stdout}) => stdout.trim());
const channel = 'netcatty:dialog:confirmCloseBusy';

async function windowTest() {
  const { app, BrowserWindow, ipcMain, dialog } = require('electron');
  const dir = process.argv[2];
  app.setPath('userData', path.join(dir, 'profile'));
  await app.whenReady();
  require(path.join(dir, 'register.cjs'))(ipcMain, BrowserWindow, {dialog});
  const win = new BrowserWindow({width: 800, height: 600, webPreferences: {preload: path.join(dir, 'preload.cjs')}});
  await win.loadURL('data:text/html,<title>Reference terminal</title>');
  for (const [keys, expected] of [[['Escape'], false], [['Return'], false], [['Tab', 'Return'], true]]) {
    const response = win.webContents.executeJavaScript('window.busyClose()');
    let dialogId;
    for (let i = 0; i < 80 && !dialogId; ++i) {
      dialogId = await xdo('search', '--onlyvisible', '--name', '^Reference busy process$').catch(() => '');
      if (!dialogId) await new Promise(r => setTimeout(r, 75));
    }
    assert(dialogId, 'native confirmation dialog did not appear');
    if (keys[0] === 'Escape') console.log('GTK dialog', await xdo('getwindowgeometry', '--shell', dialogId));
    await xdo('windowfocus', '--sync', dialogId, 'key', '--clearmodifiers', ...keys);
    assert.equal(await response, expected, keys.join(' '));
    console.log(keys.join(' '), expected ? 'closed' : 'cancelled');
  }
  win.destroy();
  app.exit(0);
}

function main() {
  const source = path.resolve(process.argv[2] || '../netcatty');
  const load = createRequire(path.join(source, 'package.json'));
  const ts = load('typescript');
  const file = 'electron/main/registerBridges.cjs';
  const tree = ts.createSourceFile(file, fs.readFileSync(path.join(source, file), 'utf8'), ts.ScriptTarget.Latest, true, ts.ScriptKind.JS);
  const registrations = [];
  function visit(node) {
    if (ts.isCallExpression(node) && node.expression.getText(tree) === 'ipcMain.handle' && node.arguments[0]?.text === channel) registrations.push(node.getText(tree));
    ts.forEachChild(node, visit);
  }
  visit(tree);
  assert.equal(registrations.length, 1);
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'netcatty-busy-dialog-'));
  try {
    fs.writeFileSync(path.join(dir, 'register.cjs'), `module.exports = (ipcMain, BrowserWindow, electronModule) => { ${registrations[0]} };`);
    fs.writeFileSync(path.join(dir, 'preload.cjs'), `const {contextBridge, ipcRenderer} = require('electron'); contextBridge.exposeInMainWorld('busyClose', () => ipcRenderer.invoke('${channel}', {title:'Reference busy process', command:'sleep'}));`);
    execFileSync(load('electron'), [__filename, dir], {stdio: 'inherit', timeout: 45000});
  } finally { fs.rmSync(dir, {recursive: true, force: true}); }
}

if (process.versions.electron) windowTest().catch(error => { console.error(error); require('electron').app.exit(1); });
else main();
