// Replay only the pinned updater modules. No Electron, real requests, or installation.
const assert = require('node:assert/strict')
const { createHash } = require('node:crypto')
const fs = require('node:fs')
const path = require('node:path')
const { createRequire } = require('node:module')
const vm = require('node:vm')

const dependencies = createRequire(path.resolve(process.argv[2], 'package.json'))
const hashes = {
  'MacUpdater': '47a521a1698333b83d4308b38c4a7bacda5f2ca6b5a3627b45bed3f4ee2549c6',
  'providers/Provider': '48601c5ceb7aaaeec096b84186a1155964128e64bbe8c009dd2d9cb9afccda37',
  'providers/GitHubProvider': 'c87a47902214b4ffead637b6fb020268a01e305de0a0a4bd809e2da2ef6676bb',
  'util': '104ee9520aecd56ec9311e2ac8980d02f86b07b20010b6b59a280c61478ce1a1',
}

function modules(archive, version) {
  const bytes = fs.readFileSync(archive)
  const index = JSON.parse(bytes.subarray(16, 16 + bytes.readUInt32LE(12)))
  function read(name) {
    const item = name.split('/').reduce((dir, key) => dir.files[key], index)
    const start = 8 + bytes.readUInt32LE(4) + Number(item.offset)
    return bytes.subarray(start, start + item.size)
  }
  assert.equal(JSON.parse(read('package.json')).version, version)
  assert.equal(JSON.parse(read('node_modules/electron-updater/package.json')).version, '6.8.3')
  return Object.fromEntries(Object.entries(hashes).map(([name, hash]) => {
    const source = read(`node_modules/electron-updater/out/${name}.js`)
    assert.equal(createHash('sha256').update(source).digest('hex'), hash)
    return [name, source.toString()]
  }))
}

const base = '/binaricat/Netcatty/releases'
const exactFeed = process.argv[5] ? fs.readFileSync(process.argv[5], 'utf8') : null
const exactMetadata = exactFeed ? dependencies('js-yaml').load(exactFeed) : null
const candidateVersion = exactMetadata?.version || '2.0.0'
assert.match(candidateVersion, /^\d+\.\d+\.\d+$/)
const download = `${base}/download/v${candidateVersion}/`
// The Electron feed intentionally lists only migration ZIPs. Canonical native ZIPs are decoys.
const published = arch => `Netcatty-${candidateVersion}-migration-mac-${arch}.zip`
const native = arch => `Netcatty-${candidateVersion}-mac-${arch}.zip`
// A hypothetical obsolete alias is a decoy; never ship it.
const obsoleteAlias = arch => `Netcatty-GPUI-${candidateVersion}-macos-${arch}.zip`
const sha512 = name => createHash('sha512').update(name).digest('base64')

async function exercise(version, sources, arch, rosetta) {
  const cache = {}
  function load(name) {
    if (cache[name]) return cache[name]
    const exports = {}
    const local = id => {
      if (id === './AppUpdater') return { AppUpdater: class {} }
      if (id === 'child_process') return { execFileSync: tool => tool === 'sysctl' && rosetta ? 'sysctl.proc_translated: 1' : '' }
      if (id.startsWith('.')) return load(path.posix.join(path.posix.dirname(name), id))
      return dependencies(id)
    }
    vm.runInNewContext(sources[name], { exports, require: local, process: { arch, env: {} }, URL }, { filename: name })
    cache[name] = exports
    return exports
  }
  const { GitHubProvider } = load('providers/GitHubProvider')
  const { MacUpdater } = load('MacUpdater')
  const cpu = rosetta ? 'arm64' : arch
  const released = [published('x64'), published('arm64')]
  const assets = [...released, native("arm64"), native("x64"), obsoleteAlias('arm64'), obsoleteAlias('x64'), 'latest-mac.yml',
    'netcatty-gpui-update-v1.json', 'netcatty-gpui-update-v1.json.sig']
  async function select(files, listed = assets, fallback = published('x64'), feed = null) {
    const requests = []
    const executor = { async request({ hostname, path }) {
      assert.equal(hostname, 'github.com')
      requests.push(path)
      // A newer manual-only RC may lead the Atom feed, never /latest.
      if (path === `${base}.atom`) return `<feed><entry><title>RC</title><link href="${base}/tag/v99.0.0-rc.1"/></entry><entry><title>Lab</title><link href="${base}/tag/v${candidateVersion}"/></entry></feed>`
      if (path === `${base}/latest`) return JSON.stringify({ tag_name: `v${candidateVersion}`, assets: listed.map(name => ({ name })) })
      assert.equal(path, download + 'latest-mac.yml')
      if (!listed.includes('latest-mac.yml')) throw new (dependencies('builder-util-runtime').HttpError)(404)
      if (feed) return feed
      return dependencies('js-yaml').dump({ version: candidateVersion, files: files.map(url => ({ url, sha512: sha512(url) })),
        path: fallback, sha512: sha512(fallback) })
    } }
    const provider = new GitHubProvider({ owner: 'binaricat', repo: 'Netcatty' },
      { currentVersion: version, allowPrerelease: false }, { platform: 'darwin', executor })
    const info = await provider.getLatestVersion()
    assert.equal(info.tag, `v${candidateVersion}`)
    assert.deepEqual(requests, [`${base}.atom`, `${base}/latest`, download + 'latest-mac.yml'])
    return MacUpdater.prototype.doDownloadUpdate.call({
      debug() {}, _logger: { info() {}, warn() {} },
      executeDownload({ fileInfo }) {
        const name = fileInfo.info.url
        assert.equal(fileInfo.url.href, `https://github.com${download}${name}`)
        const expected = feed ? exactMetadata.files.find(file => file.url === name) : { sha512: sha512(name) }
        assert.equal(fileInfo.info.sha512, expected.sha512)
        if (feed) assert.equal(fileInfo.info.size, expected.size)
        return name
      },
    }, { updateInfoAndProvider: { info, provider } })
  }
  if (exactFeed) {
    assert.deepEqual(Array.from(exactMetadata.files, file => file.url), released)
    assert.equal(exactMetadata.path, published('x64'))
    assert.equal(await select(released, assets, published('x64'), exactFeed), published(cpu))
    console.log('Actual generated channel selected', published(cpu), 'with exact SHA512/size')
  }
  for (const order of [assets, [...assets].reverse()]) {
    for (const files of [released, [...released].reverse()]) assert.equal(await select(files, order), published(cpu))
  }
  await assert.rejects(select(released, assets.filter(n => n !== 'latest-mac.yml')), { code: 'ERR_UPDATER_CHANNEL_FILE_NOT_FOUND' })
  // The provider does not test existence. A missing object still generates the original URL.
  assert.equal(await select(released, assets.filter(n => n !== published(cpu))), published(cpu))
  // This old updater would accept a canonical slim ZIP if it were in the
  // feed. The producer must never list one; merely uploading it is safe.
  assert.equal(await select([native(cpu), ...released]), native(cpu))
  assert.equal(await select([obsoleteAlias(cpu), ...released]), obsoleteAlias(cpu))
  assert.equal(await select([...released, obsoleteAlias(cpu)]), published(cpu))
  assert.equal(await select([], assets, obsoleteAlias(cpu)), obsoleteAlias(cpu))
  assert.equal(await select([published('x64')]), published('x64'))
  if (cpu === 'x64') await assert.rejects(select([published('arm64')]), { code: 'ERR_UPDATER_NO_FILES_PROVIDED' })
  else await assert.rejects(select([published('x64'), `Netcatty-${candidateVersion}-mac-arm64.dmg`]), { code: 'ERR_UPDATER_ZIP_FILE_NOT_FOUND' })
  console.log(version, arch, { rosetta }, 'selected', published(cpu), 'decoy-first', obsoleteAlias(cpu), 'x64-only', published('x64'))
}

async function main() {
  const version = process.argv[4]
  const sources = modules(process.argv[3], version)
  for (const [arch, rosetta] of [['arm64', false], ['x64', false], ['x64', true]]) {
    await exercise(version, sources, arch, rosetta)
  }
}
main().catch(error => { console.error(error); process.exitCode = 1 })
