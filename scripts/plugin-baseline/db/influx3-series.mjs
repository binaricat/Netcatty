import { coldInflux } from './influx3-cold.mjs';
import assert from 'node:assert/strict';
import { seriesGuest } from './series-guest.mjs';

const digest = 'sha256:99894fb21b9e988f24194a33801e375d94cd1c2fd9611ec248e76493eaed028f';
await seriesGuest({
  image: 'docker.io/library/influxdb@' + digest,
  digest,
  remotePort: 8181,
  args: ['influxdb3', 'serve', '--node-id', 'test', '--object-store', 'memory'],
}, async ({ request, mode, workbench, connections, exec, execInput }) => {
  const version = exec('influxdb3', '--version').trim();
  assert.match(version, /Core, 3\.12\.4,/);
  const { token } = JSON.parse(exec('influxdb3', 'create', 'token', '--admin', '--format', 'json'));
  assert(token);
  const headers = { Authorization: 'Bearer ' + token };
  const denied = await request('/api/v3/query_sql?db=probe&q=SELECT%201');
  assert.equal(denied.status, 401);
  console.log(version, 'unauthenticated query rejected', denied.status);
  const seed = await request('/api/v3/write_lp?db=probe', {
    method: 'POST', headers,
    body: 'sample,region=north reading=37i\nsample,region=south reading=53i,caption="温度"',
  });
  assert.equal(seed.ok, true, await seed.text());
  const second = await request('/api/v3/write_lp?db=second', {
    method: 'POST', headers, body: 'remote_sample,region=east reading=7081i',
  });
  assert.equal(second.ok, true, await second.text());
  const query = (q, db = 'probe') => request('/api/v3/query_sql', {
    method: 'POST', headers: { ...headers, 'Content-Type': 'application/json' },
    body: JSON.stringify({ db, q, format: 'json' }),
  });
  const insert = await query("INSERT INTO sample (region, reading) VALUES ('tmp', 55)");
  assert(!insert.ok);
  assert.match(await insert.text(), /DML not supported/);
  const list = await request('/api/v3/configure/database?format=json', { headers });
  const names = (await list.json()).map(row => row['iox::database']);
  assert(names.includes('probe') && names.includes('second'));
  async function verify() {
    const res = await query('SELECT region, reading, caption FROM sample ORDER BY region');
    const rows = await res.json();
    assert.deepEqual(rows, [
      { region: 'north', reading: 37 },
      { region: 'south', reading: 53, caption: '温度' },
    ]);
    const other = await query('SELECT reading FROM remote_sample', 'second');
    assert.deepEqual(await other.json(), [{ reading: 7081 }]);
    console.log('Independent sparse rows', rows, 'second database reading 7081');
  }
  await verify();
  if (process.env.NETCATTY_INFLUX_TRANSITION === '1') {
    assert.equal(mode, 'original');
    assert(process.env.NETCATTY_UPGRADE_PACKAGES);
    const rotate = async () => {
      const result = execInput(token + '\n', 'sh', '-c',
        'read -r INFLUXDB3_AUTH_TOKEN && export INFLUXDB3_AUTH_TOKEN && echo yes | influxdb3 create token --admin --regenerate --format json');
      let replacement;
      try { replacement = JSON.parse(result.slice(result.indexOf('{'))).token; } catch { throw new Error('Invalid token rotation reply'); }
      assert(replacement && replacement !== token);
      assert.equal((await query('SELECT 1')).status, 401);
      headers.Authorization = 'Bearer ' + replacement;
      assert.equal((await query('SELECT 1')).status, 200);
      console.log('Token rotated, old token rejected and replacement authenticated');
      return replacement;
    };
    await coldInflux(workbench, token, connections, rotate);
    await verify();
    return;
  }
  await workbench({
    engine: 'influxdb3', database: 'probe', password: '', influxToken: token,
    influxRestart: mode === 'repaired',
    influxRepaired: mode === 'repaired',
  }, [token]);
  if (mode === 'repaired') await coldInflux(workbench, token, connections);
  await verify();
});
