const { app, protocol, BrowserWindow } = require('electron');
const fs = require('node:fs');
const assert = require('node:assert/strict');
const path = require('node:path');
const root = fs.realpathSync(process.argv[2]);
const mode = process.argv[3];
assert.equal(path.dirname(path.dirname(root)), fs.realpathSync(require('node:os').tmpdir()));
assert.equal(path.basename(root), 'netcatty');
assert.equal(fs.readFileSync(path.join(root, 'fixture-only'), 'utf8'), 'Netcatty');
assert(['rollback', 'healthy', 'reference', 'clone', 'original', 'edited'].includes(mode));
app.commandLine.appendSwitch('use-mock-keychain');
app.setPath('userData', root);
app.setPath('sessionData', root);
protocol.registerSchemesAsPrivileged([{scheme:'app', privileges:{standard:true, secure:true}}]);

async function inspect(mode) {
  const seed = !['original', 'edited'].includes(mode);
  const image = '![图](data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAECAIAAAA8r+mnAAAAEUlEQVR4nGN4y7scK2KgngQAN/o0IVbMUcUAAAAASUVORK5CYII=)';
  const future = {nested:[false, null, '猫']};
  const note = {id:'n', title:'旧', content:image, createdAt:1, updatedAt:2, future};
  const history = {id:'cmd', hostId:'h', hostLabel:'host', command:'ls', sessionId:'s', timestamp:1, future};
  const log = {id:'log', hostId:'h', hostLabel:'host', hostname:'example.invalid', username:'test', protocol:'ssh', startTime:1, localUsername:'user', localHostname:'local', saved:true, future};
  const chat = {id:'chat', title:'旧', agentId:'catty', scope:{type:'global'}, createdAt:1, updatedAt:2, messages:[{id:'m',role:'assistant',content:'原文',timestamp:1,future:{nested:[false,null,'猫']}}],future};
  const replay = {id:'log',data:'旧回放',future};
  if (mode === 'reference') chat.messages[0].future = future;
  if (mode === 'clone') chat.messages[0].future = structuredClone(future);
  async function entry(name, store, row) {
    const db = await new Promise((resolve,reject) => {
      const req = indexedDB.open(name,1);
      req.onupgradeneeded = () => {
        if (!seed) return req.transaction.abort();
        req.result.createObjectStore(store,{keyPath:'id'});
        if (store === 'sessions') req.result.createObjectStore('meta',{keyPath:'key'});
      };
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error);
    });
    try {
      return await new Promise((resolve,reject) => {
        const tx = db.transaction(store,seed ? 'readwrite' : 'readonly');
        const rows = tx.objectStore(store);
        if (seed) rows.add(row);
        const all = rows.getAll();
        tx.oncomplete = () => resolve(all.result);
        tx.onabort = () => reject(tx.error);
      });
    } finally { db.close(); }
  }
  const actual = {}, expected = {};
  for (const [key,row] of Object.entries({netcatty_notes_v1:note, netcatty_shell_history_v1:history, netcatty_connection_logs_v1:log, netcatty_future_v9:future})) {
    if (seed) localStorage.setItem(key, JSON.stringify([row]));
    actual[key] = JSON.parse(localStorage.getItem(key));
    expected[key] = [row];
  }
  actual.chat = await entry('netcatty_ai_sessions','sessions',chat);
  actual.replay = await entry('netcatty_connection_log_terminal_data','entries',replay);
  return {actual,expected:{...expected,chat:[chat],replay:[replay]}};
}

app.whenReady().then(async () => {
  protocol.handle('app', () => new Response('<body>test</body>', {headers:{'Content-Type':'text/html'}}));
  const win = new BrowserWindow({show:false,webPreferences:{sandbox:true,contextIsolation:true,nodeIntegration:false}});
  await win.loadURL('app://netcatty/index.html');
  const {actual,expected} = await win.webContents.executeJavaScript(`(${inspect})(${JSON.stringify(mode)})`);
  if (mode === 'edited') {
    expected.netcatty_notes_v1[0].title = '新';
    expected.netcatty_notes_v1[0].content += '\n新增';
  }
  assert.deepEqual(actual,expected);
  win.webContents.session.flushStorageData();
  app.quit();
}).catch(error => { console.error(error); app.exit(1); });
