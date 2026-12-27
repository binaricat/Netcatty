// Node 22. Read only pinned ASARs and the pinned 1.2.4 latest.yml. No Electron app.
const assert = require('node:assert/strict');
const path = require('node:path');
const vm = require('node:vm');
const pins = {
  '1.2.3': '63e44bd9eca6d003e7d686f0b4ffc4126e7d40bdab612ee13b3a4b38b07cab54',
  '1.2.4': 'b67e09734e5606e4a6db91b7be70b591c052227433c5e98b7250b025e48b46d4',
};
function pinned(file, digest) {
  const b = require('node:fs').readFileSync(file);
  assert.equal(require('node:crypto').createHash('sha256').update(b).digest('hex'), digest);
  return b;
}
function archive(file, digest) {
  const b = pinned(file, digest);
  const root = JSON.parse(b.toString('utf8', 16, 16 + b.readUInt32LE(12)));
  const base = 8 + b.readUInt32LE(4);
  return name => {
    const entry = name.split('/').reduce((d, k) => d?.files?.[k], root);
    if (!entry?.offset) return undefined;
    const start = base + Number(entry.offset);
    return b.toString('utf8', start, start + entry.size);
  };
}

async function run(read, version, form, enabled, manifest, config) {
  const env = form.startsWith('portable') ? {
    PORTABLE_EXECUTABLE_DIR: 'C:\\stick', PORTABLE_EXECUTABLE_FILE: 'C:\\stick\\Netcatty.exe',
    PORTABLE_EXECUTABLE_APP_FILENAME: 'Netcatty',
  } : {};
  const app = { version, getVersion: () => version, isPackaged: true, getPath: () => 'C:\\app\\Netcatty.exe', setPath() {} };
  const fs = {
    existsSync: file => form.endsWith('+data') && file.endsWith('\\data'),
    statSync: () => ({ isDirectory: () => true }),
    readFileSync(file) {
      assert(file.endsWith('auto-update-pref.json'));
      if (enabled) throw Error('absent preference');
      return '{"enabled":false}';
    },
  };
  let timer;
  const context = vm.createContext({
    process: { platform: 'win32', arch: 'x64', env, versions: { electron: 'packaged' } },
    setTimeout(fn) { timer = fn; return 1; }, clearTimeout() {}, setImmediate() {},
    URL, Buffer, console: { log() {}, warn() {}, error: console.error },
  }, { codeGeneration: { strings: false, wasm: false } });
  // No ambient require, network, filesystem, shell or executable adapter in guest modules.
  const mocks = {
    fs, 'node:fs': fs, path: path.win32, 'node:path': path.win32,
    events: require('node:events'), url: { URL }, os: { release: () => '10.0.26200' },
    'builder-util-runtime': { asArray: a => a, CancellationToken: class {}, CancellationError: class {} },
    'lazy-val': { Lazy: class {} }, './windowManager.cjs': {},
  };
  const cache = new Map();
  function load(id, parent = '') {
    if (Object.hasOwn(mocks, id)) return mocks[id];
    if (['crypto','fs-extra','zlib','child_process','lodash.escaperegexp','./DownloadedUpdateHelper',
      './ElectronAppAdapter','./electronHttpExecutor','./providers/GenericProvider','./providerFactory',
      './windowsExecutableCodeSignatureVerifier'].includes(id) || id.startsWith('./differentialDownloader/')) return {};
    const file = id.startsWith('.') ? path.posix.join(parent, id) : 'node_modules/' + id;
    const name = [file, file + '.js', file + '/index.js'].find(n => read(n) !== undefined);
    assert(name, `missing ${file}`);
    if (cache.has(name)) return cache.get(name).exports;
    const mod = { exports: {} };
    cache.set(name, mod);
    const factory = vm.runInContext(`(function(module,exports,require){${read(name)}\n})`, context);
    factory(mod, mod.exports, dep => load(dep, path.posix.dirname(name)));
    return mod.exports;
  }
  const data = load('./electron/portableData.cjs').applyPortableDataDirectory({ app });
  assert.equal(data?.source, form === 'portable+data' ? 'portable-launcher-directory' :
    form === 'zip+data' ? 'executable-directory' : undefined);
  const out = 'electron-updater/out/';
  const { NsisUpdater } = load(out + 'NsisUpdater');
  const updater = new NsisUpdater(null, app);
  mocks['electron-updater'] = { autoUpdater: updater };
  const bridge = load('./electron/bridges/autoUpdateBridge.cjs');
  const handlers = {};
  bridge.init({ electronModule: { app } });
  bridge.registerHandlers({ handle: (id, fn) => { handlers[id.split(':').pop()] = fn; } });
  assert(bridge.isAutoUpdateSupported() && updater.isUpdaterActive());
  const provider = Object.create(load(out + 'providers/GitHubProvider').GitHubProvider.prototype);
  provider.options = load('js-yaml').load(config);
  assert.equal(provider.options.publisherName, undefined);
  provider.baseUrl = new URL('https://github.com/');
  const info = load('js-yaml').load(manifest);
  let checks = 0, selected, request, spawn, completed = false;
  updater.getUpdateInfoAndProvider = async () => {
    checks++;
    return { info: { ...info, tag: 'v' + info.version }, provider };
  };
  // Exercise the full-download branch without a cache or transport. No real completion event.
  updater.configOnDisk = { value: provider.options };
  updater.on('update-downloaded', () => { completed = true; });
  updater.differentialDownloadInstaller = async () => true;
  updater.httpExecutor = { download: async url => { request = url.href; } };
  updater.executeDownload = async options => {
    selected = options.fileInfo.url.href;
    await options.task('in-memory-only', {}, null, async () => {});
    return [];
  };
  bridge.startAutoCheck(5000);
  await timer();
  assert.equal(checks, Number(enabled));
  assert.equal(updater.autoInstallOnAppQuit, false);
  if (!enabled) assert.equal((await handlers.check()).available, version === '1.2.3');
  if (version === '1.2.4') {
    assert.equal(selected, undefined); // Real same-version control before synthetic newer metadata.
    info.version = '1.2.5';
    info.files[0].url = 'Netcatty-1.2.5-win-x64.exe';
    if (enabled) {
      bridge.startAutoCheck(5000);
      await timer();
    } else assert.equal((await handlers.check()).available, true);
  }
  if (!enabled) {
    assert.equal(selected, undefined);
    assert.equal((await handlers.download()).success, true);
  }
  await updater.downloadPromise;
  assert.equal(selected, `https://github.com/binaricat/Netcatty/releases/download/v${info.version}/Netcatty-${info.version}-win-x64.exe`);
  assert.equal(request, selected);
  assert.equal(completed, false);
  assert.equal(spawn, undefined);
  // Separate downstream control with synthetic ready state, never a real file.
  assert.equal(await updater.verifySignature('in-memory-only'), null);
  updater.spawnLog = async (file, args) => { spawn = [file, ...args]; };
  assert.equal(updater.install(false, true), false);
  assert.equal(spawn, undefined);
  updater.downloadedUpdateHelper = { file: 'in-memory-only', downloadedFileInfo: {} };
  await handlers.install();
  assert.equal(spawn?.[0], 'in-memory-only');
  assert(spawn.includes('--updated') && !spawn.includes('/S'));
  console.log(version, form, enabled ? 'default' : 'manual', info.version, selected.split('/').pop(), 'mock spawn only');
}

(async () => {
  const manifest = pinned(process.argv[4], '32c62502e40876782d0a8618d41fef3f7a8bb6e1c7ba951b3be5888ea995ea80').toString();
  const config = pinned(process.argv[5], 'cacf9ad3fd3ad77ffe8398cc6e0d09108aaecc1810f73fc397c1aaf921f1c1a1').toString();
  for (const [i, version] of Object.keys(pins).entries()) {
    const read = archive(process.argv[i + 2], pins[version]);
    assert(read('electron/main.cjs').includes('getAutoUpdateBridge().startAutoCheck(5000)'));
    assert.match(read('node_modules/electron-updater/out/main.js'), /win32[^}]+NsisUpdater/);
    for (const form of ['installed', 'portable', 'portable+data', 'zip', 'zip+data']) {
      for (const enabled of [true, false]) await run(read, version, form, enabled, manifest, config);
    }
  }
})();
