// Run a checksum-pinned Linux server in a disposable Apple Container VM.
// No host mounts. Test tokens are supplied to the temporary profile over stdin.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createHash, randomBytes } from 'node:crypto';
import { setTimeout as sleep } from 'node:timers/promises';
import { seriesGuest } from './series-guest.mjs';

const binary = readFileSync(process.env.NETCATTY_INFLUXD);
assert.equal(createHash('sha256').update(binary).digest('hex'),
  'a92c348596d849df86286242a17a05d7b1fb0ddd1f9675e55d30f797cd9d0704');
await seriesGuest({
  image: 'docker.io/library/alpine:latest',
  digest: 'sha256:69447917796609cfd4bc55d0e4989e311549510ca3c5ee4eb768e25dce5f78bc',
  remotePort: 8086,
  args: ['sh', '-c', 'until test -x /tmp/influxd; do sleep 0.1; done; exec /tmp/influxd --reporting-disabled'],
  ready() {},
}, async ({ request, mode, workbench, execInput }) => {
  execInput(binary, 'sh', '-c', 'cat >/tmp/influxd && chmod 700 /tmp/influxd');
  for (let i = 0; i < 80; i++) {
    if (await request('/health').then(r => r.ok, () => false)) break;
    await sleep(150);
  }
  const health = await (await request('/health')).json();
  assert.match(health.version, /^v?2\.7\.11$/);
  const password = randomBytes(24).toString('hex');
  const setup = await request('/api/v2/setup', {
    method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ username: 'fixture', password, org: 'gpui-test', bucket: 'probe' }),
  });
  assert.equal(setup.status, 201);
  const { auth: { token } } = await setup.json();
  assert(token);
  const headers = { Authorization: 'Token ' + token };
  const seed = await request('/api/v2/write?org=gpui-test&bucket=probe', {
    method: 'POST', headers, body: 'sample,site=东区 reading=37i\nsample,site=西区 reading=53i',
  });
  assert.equal(seed.status, 204);
  const query = (body, auth = headers) => request('/api/v2/query?org=gpui-test', {
    method: 'POST', headers: { ...auth, 'Content-Type': 'application/vnd.flux', Accept: 'application/csv' }, body,
  });
  const flux = 'from(bucket: "probe") |> range(start: -1h) |> filter(fn: (r) => r._measurement == "sample")';
  assert.equal((await query(flux, {})).status, 401);
  const verify = async () => {
    const response = await query(flux);
    assert.equal(response.status, 200);
    const data = await response.text();
    assert.match(data, /,37,.*东区/);
    assert.match(data, /,53,.*西区/);
    console.log('Independent Flux readback', health.version, '东区 37 西区 53');
  };
  await verify();
  const update = await query('UPDATE sample SET reading = 54');
  assert.equal(update.status, 400);
  const scope = process.env.NETCATTY_INFLUX2_SCOPE;
  assert(!scope || (mode === 'repaired' && ['prior', 'fixed'].includes(scope)));
  const catalog = process.env.NETCATTY_INFLUX2_CATALOG;
  assert(!catalog || (scope === 'fixed' && ['prior', 'fixed'].includes(catalog)));
  const untargeted = process.env.NETCATTY_INFLUX2_UNTARGETED === '1';
  assert(!untargeted || catalog === 'fixed');
  let credential = token;
  if (scope) {
    const post = async (path, body) => {
      const res = await request(path, { method: 'POST', headers: { ...headers, 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
      assert.equal(res.status, 201);
      return res.json();
    };
    const { buckets } = await (await request('/api/v2/buckets?org=gpui-test&name=probe', { headers })).json();
    const { orgID, id } = buckets.find(b => b.name === 'probe');
    const hiddenBucket = await post('/api/v2/buckets', { name: 'private', orgID });
    const readable = [id];
    if (catalog) {
      for (let i = 0; i < 210; i++) {
        const prefix = untargeted ? (i < 105 ? 'before-' : 'zzzz-after-') : 'test-';
        await post('/api/v2/buckets', { name: prefix + i, orgID });
      }
      const remote = await post('/api/v2/buckets', { name: 'zzz_remote', orgID });
      readable.push(remote.id);
      const write = await request('/api/v2/write?org=gpui-test&bucket=zzz_remote', {
        method: 'POST', headers, body: 'remote_sample,site=北区 reading=7081i',
      });
      assert.equal(write.status, 204);
    }
    const { token: reader } = await post('/api/v2/authorizations', {
      orgID, permissions: readable.map(id => ({ action: 'read', resource: { type: 'buckets', id, orgID } })),
    });
    assert(reader && reader !== token);
    const limited = { Authorization: 'Token ' + reader };
    if (catalog) {
      const pages = untargeted ? [[0, []], [100, ['probe', 'zzz_remote']], [200, []]]
        : [[0, ['probe']], [100, []], [200, ['zzz_remote']]];
      if (untargeted) {
        const tail = await request('/api/v2/buckets?org=gpui-test&limit=100&descending=true', { headers: limited });
        assert.equal(tail.status, 200);
        assert.deepEqual((await tail.json()).buckets, []);
      }
      for (const [offset, expected] of pages) {
        const response = await request('/api/v2/buckets?org=gpui-test&limit=100&offset=' + offset, { headers: limited });
        assert.equal(response.status, 200);
        const data = await response.json();
        assert.deepEqual(data.buckets.map(b => b.name), expected);
        assert(!data.links.next);
        console.log('Reader page', offset, expected, 'no next link');
      }
      const remote = await query(flux.replace('probe', 'zzz_remote').replace('"sample"', '"remote_sample"'), limited);
      assert.equal(remote.status, 200);
      assert.match(await remote.text(), /,7081,.*北区/);
    }
    const hidden = await request('/api/v2/buckets?org=gpui-test&name=private', { headers: limited });
    assert.equal(hidden.status, 200);
    assert.deepEqual((await hidden.json()).buckets, []);
    const visible = await request('/api/v2/buckets?org=gpui-test&name=probe', { headers: limited });
    assert.deepEqual((await visible.json()).buckets.map(b => b.name), ['probe']);
    assert.equal((await query(flux.replace('probe', 'private'), limited)).status, 404);
    const deniedWrite = await request('/api/v2/write?org=gpui-test&bucket=probe', {
      method: 'POST', headers: limited, body: 'sample,site=denied reading=54i',
    });
    assert.equal(deniedWrite.status, 403);
    console.log('Reader verified: probe visible, private hidden, write denied');
    if (untargeted) {
      const { token: noRead } = await post('/api/v2/authorizations', {
        orgID, permissions: [{ action: 'write', resource: { type: 'buckets', id: hiddenBucket.id, orgID } }],
      });
      assert(noRead && noRead !== token && noRead !== reader);
      const empty = { Authorization: 'Token ' + noRead };
      for (const offset of [0, 100, 200]) {
        const response = await request('/api/v2/buckets?org=gpui-test&limit=100&offset=' + offset, { headers: empty });
        assert.equal(response.status, 200);
        assert.deepEqual((await response.json()).buckets, []);
      }
      const emptyLog = await workbench({ engine: 'influxdb', database: '', password: '',
        influxToken: noRead, influxNoRead: true, influxRepaired: true,
      }, [token, noRead, password]);
      assert.match(emptyLog, /empty catalog editor ready/);
    }
    credential = reader;
  }
  const log = await workbench({ engine: 'influxdb', database: 'probe', password: '',
    influxUntargeted: untargeted,
    influxCatalog: catalog ? catalog === 'fixed' : undefined,
    influxScoped: scope ? scope === 'fixed' : undefined,
    influxToken: credential, influxRestart: mode === 'repaired', influxRepaired: mode === 'repaired',
  }, [credential, token, password]);
  if (untargeted) assert.match(log, /saved starting bucket empty: true/);
  if (catalog) assert(log.includes('InfluxDB 2 later bucket visible: ' + (catalog === 'fixed')));
  if (scope) {
    assert(log.includes('InfluxDB 2 inaccessible bucket rejected: ' + (scope === 'fixed')));
    assert.match(log, /missing organization rejected, corrected reader accepted/);
  }
  assert(log.includes('InfluxDB 2 invalid token rejected: ' + (mode === 'repaired')));
  assert.match(log, /authenticated Flux query and measurement grid/);
  if (mode === 'repaired') {
    assert.match(log, /protected token and fresh sum 90/);
    assert.match(log, /cleared saved token and removed last secret/);
  }
  await verify();
});
