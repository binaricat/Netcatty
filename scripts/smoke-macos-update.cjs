// node scripts/smoke-macos-update.cjs ../Netcatty [previous GPUI binary]
// For direct migration replace [previous GPUI binary] with --direct /path/to/ui-test-binary.
// Requires an Electron checkout with npm dependencies and a GPUI Release build.
// Exercise the legacy downloader, never Squirrel installation or /Applications.
const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { createHash } = require('node:crypto')
const fs = require('node:fs')
const http = require('node:http')
const { createRequire } = require('node:module')
const os = require('node:os')
const path = require('node:path')

const sha512 = bytes => createHash('sha512').update(bytes).digest('base64')
const digest = file => sha512(fs.readFileSync(file))
const filename = 'Netcatty-2.0.0-mac-' + process.arch + '.zip'
const executable = 'Contents/MacOS/Netcatty'

function stage(root, binary, version) {
  const bundle = path.join(root, 'Netcatty.app')
  const dest = path.join(bundle, executable)
  fs.mkdirSync(path.dirname(dest), { recursive: true })
  fs.copyFileSync(binary, dest)
  fs.writeFileSync(path.join(bundle, 'Contents/Info.plist'), `<plist version="1.0"><dict>
    <key>CFBundleIdentifier</key><string>com.netcatty.app</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>${version}</string>
    <key>CFBundleVersion</key><string>${version}</string>
    <key>CFBundleExecutable</key><string>Netcatty</string>
    <key>NetcattyNativeRuntime</key><string>gpui</string>
  </dict></plist>`)
  return bundle
}

async function download(legacy, app, root, feed, mode, expected) {
  const { MacUpdater } = legacy('electron-updater/out/MacUpdater')
  const updater = new MacUpdater()
  updater.logger = null
  const updaterRequire = createRequire(legacy.resolve('electron-updater/out/MacUpdater'))
  updater.currentVersion = updaterRequire('semver').parse('1.2.4')
  updater.app = {
    version: '1.2.4', name: 'update-smoke', baseCachePath: root, userDataPath: root,
    isPackaged: false, whenReady: () => app.whenReady(),
  }
  const config = path.join(root, 'dev-app-update.yml')
  fs.writeFileSync(config, 'updaterCacheDirName: cache-' + mode + '\n')
  updater.updateConfigPath = config
  updater.forceDevUpdateConfig = true
  updater.autoInstallOnAppQuit = false
  updater.autoDownload = mode === 'auto'
  updater.disableDifferentialDownload = true
  // Stop at the Squirrel boundary. Even a regression cannot trigger a real install.
  updater.nativeUpdater = {
    setFeedURL({ url }) { assert.match(url, /^http:\/\/127\.0\.0\.1:/) },
  }
  const github = mode === 'auto' || mode === 'missing'
  updater.setFeedURL(github
    ? { provider: 'github', owner: 'binaricat', repo: 'Netcatty', protocol: 'http', host: new URL(feed).host }
    : { provider: 'generic', url: feed + mode + '/' })
  let saved
  updater.on('update-downloaded', event => { saved = event.downloadedFile })
  try {
    if (mode === 'missing') {
      await assert.rejects(updater.checkForUpdates(), { code: 'ERR_UPDATER_CHANNEL_FILE_NOT_FOUND' })
      assert.equal(saved, undefined)
      return
    }
    const check = await updater.checkForUpdates()
    assert.equal(check.updateInfo.version, '2.0.0')
    if (mode === 'auto') {
      assert.ok(check.downloadPromise)
      await check.downloadPromise
    } else {
      assert.equal(check.downloadPromise, null)
      if (mode === 'dmg-only') {
        await assert.rejects(updater.downloadUpdate(), { code: 'ERR_UPDATER_ZIP_FILE_NOT_FOUND' })
        assert.equal(saved, undefined)
        return
      }
      if (mode === 'corrupt') {
        await assert.rejects(updater.downloadUpdate(), /checksum mismatch|sha512 mismatch/i)
        assert.equal(saved, undefined)
        return
      }
      await updater.downloadUpdate()
    }
    assert.ok(saved.startsWith(root + path.sep))
    assert.equal(digest(saved), expected)
    return saved
  } finally {
    updater.closeServerIfExists()
  }
}

async function smoke(legacy, app, root) {
  const binary = path.resolve(__dirname, '../target/release/netcatty-gpui')
  const current = stage(path.join(root, 'installed'), process.env.NC_PREVIOUS, '1.0.0')
  const original = digest(path.join(current, executable))
  const candidate = stage(path.join(root, 'candidate'), binary, '2.0.0')
  if (process.env.NC_PROBE_BIN) {
    const resources = path.join(candidate, 'Contents/Resources')
    fs.mkdirSync(resources)
    fs.renameSync(path.join(root, 'fallback.zip'), path.join(resources, 'fallback.zip'))
    execFileSync('/usr/bin/codesign', ['--force', '--sign', '-', candidate])
  }
  const zip = path.join(root, filename)
  execFileSync('/usr/bin/ditto', ['-c', '-k', '--keepParent', candidate, zip])
  const expected = digest(zip)
  const file = { url: filename, sha512: expected, size: fs.statSync(zip).size }
  const manifest = JSON.stringify({ version: '2.0.0', files: [file], path: filename, sha512: expected })
  let publishManifest = false
  const releases = '/binaricat/Netcatty/releases'
  const tag = 'v2.0.0'
  const assets = releases + '/download/' + tag + '/'
  const server = http.createServer((req, res) => {
    const route = req.url.split('?')[0]
    if (route === releases + '.atom') {
      return res.end('<feed><entry><title>Test</title><link href="' + releases + '/tag/' + tag + '"/></entry></feed>')
    }
    if (route === '/api/v3/repos' + releases + '/latest') return res.end(JSON.stringify({ tag_name: tag }))
    if (route === '/dmg-only/latest-mac.yml') return res.end(manifest.replaceAll('.zip', '.dmg'))
    const allowed = ['/manual/', '/corrupt/']
    if (publishManifest) allowed.push(assets)
    if (allowed.some(prefix => route === prefix + 'latest-mac.yml')) return res.end(manifest)
    if (!allowed.some(prefix => route === prefix + filename)) return res.writeHead(404).end()
    res.setHeader('Content-Length', file.size)
    if (route.startsWith('/corrupt/')) {
      res.write(Buffer.from([0])) // Replace the ZIP's first byte without changing length.
      fs.createReadStream(zip, { start: 1 }).pipe(res)
    } else {
      fs.createReadStream(zip).pipe(res)
    }
  })
  await new Promise((resolve, reject) => server.once('error', reject).listen(0, '127.0.0.1', resolve))
  try {
    const feed = 'http://127.0.0.1:' + server.address().port + '/'
    for (const mode of ['missing', 'dmg-only', 'corrupt', 'manual', 'auto']) {
      publishManifest = mode === 'auto'
      const saved = await download(legacy, app, root, feed, mode, expected)
      assert.equal(digest(path.join(current, executable)), original)
      console.log('PASS MacUpdater', mode)
      if (!saved) continue
      const staging = path.join(root, mode)
      execFileSync('/usr/bin/ditto', ['-x', '-k', saved, staging])
      const next = path.join(staging, 'Netcatty.app')
      assert.equal(digest(path.join(next, executable)), digest(path.join(candidate, executable)))
      if (mode === 'auto' && process.env.NC_PROBE_BIN) {
        fs.renameSync(next, path.join(root, 'downloaded.app'))
        continue
      }
      const backup = path.join(root, 'backup')
      fs.renameSync(current, backup)
      try {
        fs.renameSync(next, current)
        execFileSync(path.join(current, executable), ['--check-bundled-assets'], { stdio: 'inherit' })
      } finally {
        if (fs.existsSync(current)) fs.renameSync(current, next)
        fs.renameSync(backup, current)
      }
      assert.equal(digest(path.join(current, executable)), original)
      assert.match(fs.readFileSync(path.join(current, 'Contents/Info.plist'), 'utf8'), /<string>1\.0\.0<\/string>/)
      console.log('PASS simulated bundle swap and rollback')
    }
  } finally {
    server.close()
  }
}

if (process.platform !== 'darwin') throw new Error('Requires macOS')
if (!process.versions.electron) {
  const manifest = path.resolve(process.argv[2] || '../Netcatty', 'package.json')
  const electron = createRequire(manifest)('electron')
  const direct = process.argv[3] === '--direct'
  const probe = direct ? fs.realpathSync(process.argv[4]) : ''
  const previous = path.resolve((!direct && process.argv[3]) || path.join(__dirname, '../target/release/netcatty-gpui'))
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'netcatty-update-'))
  try {
    const runtime = direct ? require('./test-lab/direct-upgrade.cjs').prepare(root, electron) : electron
    execFileSync(runtime, ['--use-mock-keychain', __filename], {
      cwd: root, timeout: 120000, stdio: 'inherit',
      env: { HOME: root, CFFIXED_USER_HOME: root, TMPDIR: root, NC_SOURCE: manifest, NC_PREVIOUS: previous, NC_PROBE_BIN: probe },
    })
    if (direct) require('./test-lab/direct-upgrade.cjs').exercise(root, probe)
  } finally {
    fs.rmSync(root, { recursive: true, force: true })
  }
} else {
  const { app } = require('electron')
  const root = process.env.HOME
  assert.equal(fs.realpathSync(root), process.cwd())
  assert.ok(path.basename(root).startsWith('netcatty-update-'))
  app.setPath('userData', root)
  app.setPath('sessionData', root)
  app.dock.hide()
  app.whenReady().then(() => smoke(createRequire(process.env.NC_SOURCE), app, root))
    .then(() => app.exit(0), error => { console.error(error); app.exit(1) })
}
