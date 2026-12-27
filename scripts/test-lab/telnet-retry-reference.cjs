// Run with Electron from a disposable Netcatty 2006ae15 checkout after build:preload.
// Use an isolated HOME, TMPDIR and --user-data-dir. No system input or visible windows.
// For --ssh apply the reference checkout's patches/ssh2+1.17.0.patch if install scripts were skipped.
const assert = require('node:assert/strict');
const { once } = require('node:events');
const { createRequire } = require('node:module');
const net = require('node:net');
const path = require('node:path');
const { setTimeout: delay } = require('node:timers/promises');
const electron = require('electron');
const { app, BrowserWindow, ipcMain, MessageChannelMain, utilityProcess } = electron;
const ref = createRequire(path.resolve('package.json'));
const bridge = ref('./electron/bridges/terminalBridge.cjs');
const { createTerminalOutputChannel } = ref('./electron/bridges/terminalOutputChannel.cjs');
const { createTerminalWorkerManager } = ref('./electron/bridges/terminalWorkerManager.cjs');

async function run() {
  electron.protocol.handle('app', () => new Response('<div id="root"></div>', {
    headers: { 'Content-Type': 'text/html' },
  }));
  const terminalOutputChannel = createTerminalOutputChannel({ MessageChannelMain });
  const deps = { electronModule: electron, terminalOutputChannel };
  const worker = createTerminalWorkerManager({ ...deps, utilityProcess, MessageChannelMain,
    userDataDir: app.getPath('userData') });
  const ssh = process.argv.includes('--ssh');
  const sessions = new Map();
  bridge.init({ ...deps, sessions });
  if (ssh) {
    const sshBridge = ref('./electron/bridges/sshBridge.cjs');
    sshBridge.init({ ...deps, sessions });
    sshBridge.registerHandlers(ipcMain, { terminalWorkerManager: worker });
  }
  bridge.registerHandlers(ipcMain, { terminalWorkerManager: worker });
  const win = new BrowserWindow({ show: false, webPreferences: {
    preload: path.resolve('electron/preload.bundle.cjs'), sandbox: true,
    contextIsolation: true, backgroundThrottling: false,
  }});
  const evaluate = code => win.webContents.executeJavaScript(code);
  const streams = [[], []];
  const crypto = require('node:crypto');
  const password = ssh ? crypto.randomBytes(24).toString('hex') : undefined;
  const fingerprints = [], peers = [];
  const servers = streams.map(list => {
    function record(socket) {
      const stream = { socket, data: '' };
      list.push(stream);
      socket.on('data', bytes => { stream.data += bytes.toString('latin1'); });
    }
    if (!ssh) return net.createServer(record);
    const { Server, utils } = ref('ssh2');
    const key = crypto.generateKeyPairSync('rsa', { modulusLength: 2048 }).privateKey.export({ type: 'pkcs1', format: 'pem' });
    fingerprints.push(crypto.createHash('sha256').update(utils.parseKey(key).getPublicSSH()).digest('base64').replace(/=+$/, ''));
    return new Server({ hostKeys: [key] }, peer => {
      peers.push(peer);
      peer.on('authentication', auth => {
        if (auth.method === 'password' && auth.username === 'lab' && auth.password === password) auth.accept();
        else auth.reject(['password']);
      });
      peer.on('ready', () => peer.on('session', accept => {
        const session = accept();
        session.on('pty', accept => accept());
        session.on('shell', accept => {
          const channel = accept();
          record(channel);
          channel.write('READY\r\n');
        });
      }));
    });
  });
  const listen = (server, port) => once(server.listen(port, '127.0.0.1'), 'listening');
  async function exchange(index, marker) {
    await evaluate(`lab.send(${index}, '${marker}')`);
    let replied = false;
    for (let i = 0; i < 250; i++) {
      const stream = streams[index][0];
      if (!replied && stream?.data.includes(marker)) {
        stream.socket.write(`ACK-${marker}\r\n`);
        replied = true;
      }
      if (replied && await evaluate(`lab.sees(${index}, 'ACK-${marker}')`)) {
        assert.equal(await evaluate(`lab.sees(${1 - index}, 'ACK-${marker}')`), false);
        return;
      }
      await delay(20);
    }
    throw Error(`Missing round trip: ${marker}, server received=${replied}`);
  }
  try {
    await Promise.all(servers.map(server => listen(server, 0)));
    const ports = servers.map(s => s.address().port);
    await once(servers[0].close(), 'close');
    const bundle = await ref('esbuild').build({
      stdin: { contents: require('node:fs').readFileSync(path.join(__dirname, 'telnet-retry-renderer.js'), 'utf8'),
        resolveDir: process.cwd() },
      bundle: true, write: false, define: { 'process.env.NODE_ENV': '"production"', 'import.meta': '{}' },
    });
    await win.loadURL('app://netcatty/index.html');
    await evaluate(bundle.outputFiles[0].text);
    await evaluate(`lab.setup(${JSON.stringify({ports, password, fingerprints})})`);
    assert.equal(await evaluate('lab.connect(1)'), 'connected');
    await exchange(1, 'BEFORE');
    assert.match(await evaluate('lab.connect(0)'), /ECONNREFUSED/);
    await exchange(1, 'DURING');
    await listen(servers[0], ports[0]);
    assert.equal(await evaluate('lab.connect(0)'), 'connected');
    await exchange(0, 'OVERRIDDEN');
    await exchange(1, 'SAVED');
    assert.deepEqual(streams.map(list => list.length), [1, 1]);
    assert(!streams[1][0].socket.destroyed);
    assert(!/BEFORE|DURING|SAVED/.test(streams[0][0].data));
    assert(!streams[1][0].data.includes('OVERRIDDEN'));
    if (ssh) assert.equal(peers.length, 2);
    console.log(ssh ? 'SSH' : 'Telnet', 'PASS: refused, retried; OVERRIDDEN and BEFORE/DURING/SAVED on two sockets');
  } finally {
    await Promise.all(peers.map(peer => new Promise(resolve => {
      peer.once('close', resolve);
      peer.end();
    })));
    win.destroy();
    worker.stop();
    if (!ssh) for (const stream of streams.flat()) stream.socket.destroy();
    for (const server of servers) server.close();
  }
}

electron.protocol.registerSchemesAsPrivileged([{ scheme: 'app', privileges: { standard: true, secure: true } }]);
app.dock?.hide();
process.on('uncaughtException', err => { console.error(err); app.exit(1); });
app.disableHardwareAcceleration();
setTimeout(() => app.exit(2), 45000);
app.whenReady().then(run).then(() => app.exit(0), err => { console.error(err); app.exit(1); });
