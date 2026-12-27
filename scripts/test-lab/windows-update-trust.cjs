// Isolated acceptance model, not a production manifest parser or Authenticode verifier.
// No file, environment, registry, network or installer inputs. All roots die on exit.
const assert = require('node:assert/strict');
const { createHash, generateKeyPairSync, randomUUID, sign, verify } = require('node:crypto');
const key = () => generateKeyPairSync('ed25519');
const local = key(), release = key(), publisher = key(), stranger = key();
const sha = bytes => createHash('sha256').update(bytes).digest('hex');
const publisherId = sha(publisher.publicKey.export({ type: 'spki', format: 'der' }));
const identity = { product: 'com.netcatty.app', channel: 'stable', os: 'windows', publisherId };
const forms = ['installed', 'portable', 'zip'];
const arches = ['x86_64', 'aarch64'];
const targets = forms.flatMap(form => arches.map(arch => ({ form, arch })));
const bytes = value => Buffer.from(JSON.stringify(value));
function seal(root, value) {
  const body = bytes(value);
  return { body, signature: sign(null, body, root.privateKey) };
}
function open(root, envelope) {
  if (!envelope || !Buffer.isBuffer(envelope.body) || !Buffer.isBuffer(envelope.signature) ||
      envelope.signature.length !== 64 || !verify(null, envelope.body, root.publicKey, envelope.signature)) return null;
  try { return JSON.parse(envelope.body); } catch { return null; }
}
const matches = (value, expected) => value != null &&
  Object.entries(expected).every(([k, v]) => Object.hasOwn(value, k) && value[k] === v);
const validTarget = t => matches(t, identity) && forms.includes(t.form) && arches.includes(t.arch);
const targetOf = ({ form, arch }) => ({ form, arch });
const source = '2.0.0', next = '2.1.0';
const index = { schema: 'offline-windows-fixture', ...identity, version: next, tag: `v${next}` };

// The trusted host observation is independent of the receipt and the supplied update.
// In this lab it is an in-memory capability, never reconstructed from a copied directory.
function preflight(host, receipt, catalog, candidate) {
  const current = open(local, receipt);
  if (!host?.instance || !Buffer.isBuffer(host.image) || !validTarget(current) || !matches(current, {
    instance: host.instance, version: host.version, arch: host.arch, image: sha(host.image),
  })) return 'local';
  const manifest = open(release, catalog);
  if (!matches(manifest, index) || !Array.isArray(manifest.assets) || !manifest.assets.every(validTarget)) return 'catalog';
  if (typeof current.version !== 'string' || !/^\d+\.\d+\.\d+$/.test(current.version)) return 'version';
  const from = current.version.split('.').map(Number);
  if (from.join('.') !== current.version || !from.some(Boolean) || from.some(n => n > 0xffffffff)) return 'version';
  const to = manifest.version.split('.').map(Number);
  const changed = to.findIndex((n, i) => n !== from[i]);
  if (changed < 0 || to[changed] < from[changed]) return 'version';
  const rows = manifest.assets.filter(row => matches(row, targetOf(current)));
  if (rows.length !== 1) return 'route';
  const row = rows[0];
  const url = `https://fixture.invalid/${manifest.tag}/${current.form}/${current.arch}`;
  if (!candidate || candidate.url !== url || row.url !== url || !Buffer.isBuffer(candidate.body) ||
      row.size !== candidate.body.length || row.size < 1 || row.size > 512 * 1024 * 1024 ||
      row.sha256 !== sha(candidate.body)) return 'content';
  // A signed synthetic payload stands in for independently verified container + inner identity.
  const payload = open(publisher, candidate);
  if (!matches(payload, { ...identity, ...targetOf(current), version: manifest.version })) return 'publisher';
  return 'fixture-match';
}

function pack(target, overrides = {}, signer = publisher) {
  const payload = { ...identity, ...target, version: next, ...overrides };
  const url = `https://fixture.invalid/v${next}/${target.form}/${target.arch}`;
  const candidate = { ...seal(signer, payload), url };
  const row = { ...identity, ...target, url, size: candidate.body.length, sha256: sha(candidate.body) };
  return { candidate, row };
}
const packages = targets.map(t => pack(t));
const rows = packages.map(p => p.row);
const catalog = (assets, extra = {}) => seal(release, { ...index, assets, ...extra });
const all = catalog(rows);
let accepted = 0, rejected = 0;
for (const [i, target] of targets.entries()) {
  const host = { instance: randomUUID(), image: bytes({ version: source, arch: target.arch }),
    version: source, arch: target.arch };
  const record = { ...identity, ...target, instance: host.instance, image: sha(host.image), version: source };
  const receipt = seal(local, record);
  const { row, candidate } = packages[i];
  function expect(result, changes = {}) {
    const v = { host, receipt, catalog: all, candidate, ...changes };
    assert.equal(preflight(v.host, v.receipt, v.catalog, v.candidate), result, `${target.form}/${target.arch}: ${result}`);
    if (result === 'fixture-match') accepted++; else rejected++;
  }
  expect('fixture-match');
  expect('fixture-match', { catalog: catalog([...rows].reverse()) });
  for (const [j, other] of packages.entries()) {
    if (i === j) continue;
    expect('route', { catalog: catalog([other.row]) });
    expect('content', { candidate: { ...other.candidate, url: row.url } });
    // Even a release-signed row cannot relabel another publisher-signed payload.
    expect('publisher', { catalog: catalog([{ ...row, size: other.row.size, sha256: other.row.sha256 }]),
      candidate: { ...other.candidate, url: row.url } });
  }
  expect('local', { receipt: null, host: { ...host, path: 'Netcatty.exe', data: true, PORTABLE_EXECUTABLE_DIR: 'X:' } });
  expect('local', { receipt: seal(stranger, record) });
  expect('local', { host: null });
  expect('local', { host: { ...host, arch: arches.find(arch => arch !== target.arch) } });
  expect('local', { receipt: { ...receipt, body: bytes({ ...record, instance: randomUUID() }) } });
  expect('local', { host: { ...host, instance: randomUUID() } });
  expect('local', { host: { ...host, image: Buffer.from('substituted') } });
  for (const bad of [{ form: undefined }, { form: 'unknown' }, { arch: 'x86' }, { publisherId: 'foreign' }]) {
    expect('local', { receipt: seal(local, { ...record, ...bad }) });
  }
  for (const version of [next, '2.10.0', '0.0.0', '02.0.0', '1.0.0-beta']) {
    expect('version', { host: { ...host, version }, receipt: seal(local, { ...record, version }) });
  }
  expect('catalog', { catalog: { version: next, files: [{ url: 'Netcatty-win-x64.exe' }] } });
  expect('catalog', { catalog: seal(stranger, { ...index, assets: rows }) });
  expect('catalog', { catalog: { ...all, body: Buffer.concat([all.body, Buffer.from(' ')]) } });
  for (const bad of [{ schema: 1 }, { channel: 'beta' }, { product: 'other' }, { tag: 'v2.0.0' }]) {
    expect('catalog', { catalog: catalog(rows, bad) });
  }
  expect('catalog', { catalog: catalog([{ ...row, form: undefined }]) });
  expect('catalog', { catalog: catalog([{ ...row, arch: undefined }]) });
  expect('catalog', { catalog: catalog([{ ...row, publisherId: 'foreign' }]) });
  expect('route', { catalog: catalog([]) });
  expect('route', { catalog: catalog([...rows, row]) });
  expect('content', { catalog: catalog([{ ...row, url: 'https://other.invalid/' }]) });
  expect('content', { candidate: null });
  expect('content', { candidate: { ...candidate, body: candidate.body.subarray(1) } });
  const replaced = Buffer.from(candidate.body);
  replaced[0] ^= 1;
  expect('content', { candidate: { ...candidate, body: replaced } });
  expect('publisher', { candidate: { ...candidate, signature: undefined } });
  expect('publisher', { candidate: pack(target, {}, stranger).candidate });
  for (const bad of [{ version: source }, { os: 'linux' }, { publisherId: 'foreign' }]) {
    const mislabeled = pack(target, bad);
    expect('publisher', { catalog: catalog([mislabeled.row]), candidate: mislabeled.candidate });
  }
}
console.log(`Fixture only: ${accepted} matches, ${rejected} rejections; no installation authority`);
