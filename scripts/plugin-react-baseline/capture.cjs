const { app, BrowserWindow } = require('electron');
const { join, resolve, sep } = require('node:path');
const { createHash } = require('node:crypto');
const { readFileSync, readdirSync, writeFileSync, realpathSync } = require('node:fs');
const assert = require('node:assert/strict');
const [temp, source, fixtures, output] = process.argv.slice(2);
const language = process.env.NETCATTY_BASELINE_LOCALE ?? 'en';
assert.ok(['en', 'zh-CN'].includes(language));
const pairedLabels = {
  '02-connection-picker.json': [['New Connection', '新建连接'], ['Select Database Engine', '选择数据库引擎']],
  '02-new-panel.json': [['Select Vault Hosts', '选择 Vault 主机'], ['Panel Name', '面板名称']],
};
app.setPath('userData', temp);
app.commandLine.appendSwitch('force-device-scale-factor', '2');
app.commandLine.appendSwitch('force-color-profile', 'srgb');
app.dock?.hide();
const hash = (value) => createHash('sha256').update(value).digest('hex');
const imageTypes = { png: 'png', svg: 'svg+xml', jpg: 'jpeg', jpeg: 'jpeg', webp: 'webp' };
function images(tree, result = Object.create(null)) {
  if (tree.element === 'img' && tree.attributes?.src?.startsWith('asset:')) {
    const path = tree.attributes.src.slice(6);
    const full = realpathSync(resolve(source, path));
    assert(full.startsWith(realpathSync(join(source, 'assets')) + sep));
    const type = imageTypes[path.split('.').pop()];
    assert(type);
    result[path] = 'data:image/' + type + ';base64,' + readFileSync(full).toString('base64');
  }
  for (const node of tree.children ?? []) images(node, result);
  return result;
}
async function run() {
  const window = new BrowserWindow({
    show: false,
    width: 1100,
    height: 760,
    useContentSize: true,
    frame: false,
    webPreferences: {
      sandbox: true,
      nodeIntegration: false,
      contextIsolation: true,
      backgroundThrottling: false,
    },
  });
  const wc = window.webContents;
  wc.on('console-message', (event) => {
    if (event.level === 'error') console.error(event.message?.slice(0, 220));
  });
  wc.setWindowOpenHandler(() => ({ action: 'deny' }));
  wc.on('will-navigate', (event) => event.preventDefault());
  await window.loadFile(join(temp, 'dist/index.html'));
  const css =
    readFileSync(join(source, 'src/style.css'), 'utf8') +
    '\n*{animation:none!important;transition:none!important;caret-color:transparent!important}';
  const records = [];
  for (const theme of ['light', 'dark']) {
    const dir = join(fixtures, theme);
    const metaFile = join(fixtures, theme + '-actions.json');
    const meta = require('node:fs').existsSync(metaFile)
      ? JSON.parse(readFileSync(metaFile))
      : JSON.parse(readFileSync(join(fixtures, theme + '-run.json')));
    const files = readdirSync(dir)
      .filter((file) => file.endsWith('.json'))
      .sort();
    const dialog = files.find((file) => Object.hasOwn(pairedLabels, file));
    const paired = ['01-welcome.json', dialog];
    assert.ok(dialog && files.includes(paired[0]), 'Required original plugin checkpoints missing');
    // The English regression includes later checkpoints that change language.
    // Chinese reference mode pairs only the two states captured by GPUI.
    for (const file of language === 'en' ? files : paired) {
      const raw = readFileSync(join(dir, file), 'utf8');
      const tree = JSON.parse(raw);
      assert(tree.children.length);
      const locale = Array.isArray(meta)
        ? meta.find((s) => s.snapshot === file.slice(0, -5)).locale
        : meta.locale;
      const index = paired.indexOf(file);
      const expectedText = index < 0 ? null : pairedLabels[dialog][index][language === 'en' ? 0 : 1];
      if (expectedText) assert.equal(locale, language, file);
      for (const width of [1100, 760]) {
        window.setContentSize(width, 760);
        const data = { tree, css, assets: images(tree), theme, locale, expectedText };
        const state = await wc.executeJavaScript('window.renderFixture(' + JSON.stringify(data) + ')');
        assert.equal(state.width, width);
        assert.equal(state.height, 760);
        const shot = await wc.capturePage();
        const png = shot.toPNG({ scaleFactor: 2 });
        assert.equal(png.readUInt32BE(16), width * 2);
        assert.equal(png.readUInt32BE(20), 1520);
        const name = theme + '-' + width + '-' + file.replace(/\.json$/, '.png');
        writeFileSync(join(output, name), png);
        records.push({ name, ...state, fixture: hash(raw), image: hash(png) });
        console.log(name);
      }
    }
  }
  writeFileSync(
    join(output, 'electron.json'),
    JSON.stringify({ electron: process.versions.electron, css: hash(css), records }, null, 2),
  );
  window.destroy();
}
app
  .whenReady()
  .then(run)
  .then(() => app.exit(0))
  .catch((error) => {
    console.error(error);
    app.exit(1);
  });
