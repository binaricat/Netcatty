// Disposable macOS drill only. This is not an installer. The supervisor models
// an independent recovery launcher with a retained copy of the old release.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { execFileSync, spawnSync } = require('node:child_process')
const { createHash } = require('node:crypto')

function check(bundle, version) {
  const plist = path.join(bundle, 'Contents/Info.plist')
  const field = key => execFileSync('/usr/bin/plutil', ['-extract', key, 'raw', plist], { encoding: 'utf8' }).trim()
  assert.equal(field('CFBundleIdentifier'), 'com.netcatty.app')
  assert.equal(field('CFBundleVersion'), version)
  execFileSync('/usr/bin/codesign', ['--verify', '--strict', bundle])
}

function tree(root) {
  const files = {}
  for (const name of fs.readdirSync(root, { recursive: true }).sort()) {
    const file = path.join(root, name)
    const stat = fs.lstatSync(file)
    if (stat.isDirectory()) continue
    if (!stat.isFile()) throw new Error('Unexpected non-file in isolated profile')
    files[name] = createHash('sha256').update(fs.readFileSync(file)).digest('hex')
  }
  return files
}

function locations(root) {
  assert.match(path.basename(root), /^netcatty-update-/)
  assert.equal(fs.readFileSync(path.join(root, 'direct-fixture'), 'utf8'), 'isolated')
  return {
    app: path.join(root, 'Netcatty.app'), next: path.join(root, 'downloaded.app'),
    backup: path.join(root, 'previous.app'), data: path.join(root, 'netcatty'),
    native: path.join(root, 'netcatty-gpui'), pending: path.join(root, 'pending'),
    ready: path.join(root, 'healthy'),
  }
}

function probe(root, mode) {
  const out = execFileSync(process.env.NC_PROBE_BIN, [
    '--ignored', '--exact', 'runtime::vault_runtime::desktop_tests::direct_update_probe',
    '--test-threads=1',
  ], { cwd: root, env: { ...process.env, NC_PROBE: mode }, encoding: 'utf8', timeout: 30000 })
  assert.match(out, /1 passed; 0 failed/)
}

function prepare(dir, electron) {
  const root = fs.realpathSync(dir)
  assert.match(path.basename(root), /^netcatty-update-/)
  fs.writeFileSync(path.join(root, 'direct-fixture'), 'isolated', { flag: 'wx' })
  const { app } = locations(root)
  const run = execFileSync
  // Copy the disposable npm runtime, never inspect an installed .app or a real keychain.
  run('/usr/bin/ditto', [path.resolve(electron, '../../..'), app])
  const plist = path.join(app, 'Contents/Info.plist')
  for (const [key, value] of Object.entries({
    CFBundleIdentifier: 'com.netcatty.app', CFBundleVersion: '1.0.0', CFBundleShortVersionString: '1.0.0',
  })) run('/usr/bin/plutil', ['-replace', key, '-string', value, plist])
  run('/usr/bin/codesign', ['--force', '--sign', '-', app])
  check(app, '1.0.0')
  run('/usr/bin/ditto', ['-c', '-k', '--keepParent', app, path.join(root, 'fallback.zip')])
  return path.join(app, 'Contents/MacOS/Electron')
}

// The previous binary must be available offline even after the old updater
// has discarded its working copy. No migration hook in the old app is assumed.
function unpackFallback(root) {
  const { app, backup } = locations(root)
  check(app, '2.0.0')
  const unpack = fs.mkdtempSync(path.join(root, 'restore-'))
  execFileSync('/usr/bin/ditto', ['-x', '-k', path.join(app, 'Contents/Resources/fallback.zip'), unpack])
  const old = path.join(unpack, 'Netcatty.app')
  check(old, '1.0.0')
  fs.renameSync(old, backup)
}

function install(root, failAt) {
  const { app, next, backup, data, native, pending, ready } = locations(root)
  const interrupt = point => {
    if (point === failAt) process.kill(process.pid, 'SIGKILL')
  }
  check(app, '1.0.0')
  check(next, '2.0.0')
  fs.renameSync(app, backup)
  interrupt('between-renames')
  fs.renameSync(next, app)
  // Model the old installer finishing. No later step consults the retired app.
  fs.renameSync(backup, path.join(root, 'retired-' + failAt))
  interrupt('before-bootstrap')
  unpackFallback(root)
  // Keep both originals intact. Only the clones are exposed to the new process.
  const draft = path.join(root, 'draft')
  fs.mkdirSync(draft)
  for (const profile of [data, native]) {
    const copy = path.join(draft, path.basename(profile))
    fs.cpSync(profile, copy, { recursive: true })
    assert.deepEqual(tree(copy), tree(profile))
  }
  fs.renameSync(draft, pending)
  for (const profile of [data, native]) {
    const name = path.basename(profile)
    fs.renameSync(profile, path.join(pending, name + '.original'))
    fs.renameSync(path.join(pending, name), profile)
    interrupt('after-' + name)
  }
  execFileSync(path.join(app, 'Contents/MacOS/netcatty-gpui'), ['--check-bundled-assets'])
  if (failAt === 'denied') {
    probe(root, 'denied')
    process.exit(23)
  }
  probe(root, 'read')
  probe(root, 'write')
  interrupt('after-write')
  probe(root, 'reopen')
  fs.renameSync(pending, ready)
  interrupt('after-commit')
}

// Files left by a failed candidate stay separate from both originals.
function recover(root, failAt) {
  const { app, next, backup, data, native, pending } = locations(root)
  if (fs.existsSync(path.join(root, 'healthy'))) return
  if (!fs.existsSync(pending)) {
    if (fs.existsSync(next) && fs.existsSync(app)) return
    if (!fs.existsSync(backup)) unpackFallback(root)
    fs.mkdirSync(pending)
  }
  for (const profile of [data, native]) {
    const original = path.join(pending, path.basename(profile) + '.original')
    if (!fs.existsSync(original)) continue
    if (fs.existsSync(profile)) fs.renameSync(profile, profile + '.rejected')
    if (failAt === 'rollback') process.kill(process.pid, 'SIGKILL')
    fs.renameSync(original, profile)
  }
  if (fs.existsSync(backup)) {
    if (fs.existsSync(app)) fs.renameSync(app, next)
    fs.renameSync(backup, app)
  }
  fs.renameSync(pending, path.join(root, 'recovered'))
}

function exercise(dir, binary) {
  const root = fs.realpathSync(dir)
  assert.match(path.basename(root), /^netcatty-update-/)
  const { app, next, backup, data, native, ready } = locations(root)
  const env = { HOME: root, CFFIXED_USER_HOME: root, TMPDIR: root, NC_PROBE_BIN: binary }
  const run = (file, args) => execFileSync(file, args, { cwd: root, env, timeout: 30000 })
  const legacy = (bundle, mode) => run(path.join(bundle, 'Contents/MacOS/Electron'), [
    '--use-mock-keychain', path.resolve(__dirname, '../../app/src/runtime/electron/credentials.cjs'),
    data, mode, '30',
  ])
  const worker = (step, fault, expected) => {
    const result = spawnSync(process.execPath, [__filename, step, fault], {
      cwd: root, env, timeout: 60000, stdio: 'inherit',
    })
    if (result.error) throw result.error
    assert.equal(result.signal || result.status, expected)
  }
  check(next, '2.0.0')
  fs.mkdirSync(native)
  fs.writeFileSync(path.join(native, 'pre-existing'), 'preserve')
  fs.mkdirSync(data)
  fs.writeFileSync(path.join(data, 'fixture-only'), 'Netcatty')
  legacy(app, 'seed-system')
  legacy(app, 'seed-ai')
  legacy(app, 'verify-original')
  const faults = [
    'between-renames', 'before-bootstrap', 'after-netcatty', 'after-netcatty-gpui',
    'denied', 'after-write', 'after-commit', 'complete',
  ]
  for (const fault of faults) {
    const before = [tree(data), tree(native)]
    worker('install', fault, fault === 'complete' ? 0 : fault === 'denied' ? 23 : 'SIGKILL')
    if (fault === 'after-write') worker('recover', 'rollback', 'SIGKILL')
    worker('recover', '', 0)
    worker('recover', '', 0)
    if (fault === 'after-commit' || fault === 'complete') {
      check(app, '2.0.0')
      check(backup, '1.0.0')
      assert.deepEqual(['netcatty', 'netcatty-gpui'].map(name => tree(path.join(ready, name + '.original'))), before)
      worker('reopen', '', 0)
      // A later user-requested rollback must retain changes made in GPUI.
      // Keep a separate copy before letting Electron open the migrated DB.
      const recent = path.join(root, 'latest-' + fault)
      fs.cpSync(data, recent, { recursive: true })
      assert.deepEqual(tree(data), tree(recent))
      fs.renameSync(app, next)
      fs.renameSync(backup, app)
      check(app, '1.0.0')
      legacy(app, 'verify-rotated')
      legacy(app, 'check-system')
      worker('reopen', '', 0)
      console.log('PASS rollback with updated password and settings')
      // Reset only disposable fixtures between independent successful cases.
      if (fault === 'after-commit') {
        for (const profile of [data, native]) {
          fs.renameSync(profile, profile + '.committed')
          fs.renameSync(path.join(ready, path.basename(profile) + '.original'), profile)
        }
        fs.rmdirSync(ready)
      }
    } else {
      check(app, '1.0.0')
      assert.deepEqual([tree(data), tree(native)], before)
      legacy(app, 'verify-original')
      for (const file of [data + '.rejected', native + '.rejected', path.join(root, 'recovered')]) {
        if (fs.existsSync(file)) fs.renameSync(file, file + '-' + fault)
      }
    }
    console.log('PASS direct migration', fault)
  }
}

module.exports = { prepare, exercise }
if (require.main === module) {
  const root = process.cwd()
  assert.equal(root, process.env.HOME)
  locations(root)
  const [, , step, fault] = process.argv
  if (step === 'install') install(root, fault)
  else if (step === 'recover') recover(root, fault)
  else if (step === 'reopen') probe(root, 'reopen')
  else throw new Error('Unexpected fixture command')
}
