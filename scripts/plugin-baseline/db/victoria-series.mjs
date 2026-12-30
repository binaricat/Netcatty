import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { seriesGuest } from './series-guest.mjs';

const username = 'probe';
const password = randomBytes(16).toString('hex');
const headers = { Authorization: 'Basic ' + Buffer.from(username + ':' + password).toString('base64') };
await seriesGuest({
  image: 'docker.io/victoriametrics/victoria-metrics:v1.112.0',
  digest: 'sha256:98363e91a586c6cf095833bbb284eddc303d606aa018d6757a74e35a4a4e9afb',
  remotePort: 8428,
  args: ['-httpAuth.username=' + username, '-httpAuth.password=' + password,
    '-search.latencyOffset=0s', '-search.disableCache'],
}, async ({ request: send, mode, workbench }) => {
  const request = (path, options) => send(path, { headers, ...options });
  async function verify() {
    const res = await request('/api/v1/query?query=gpui_sample&nocache=1');
    assert.equal(res.status, 200);
    const { data } = await res.json();
    const rows = data.result.map(({ metric, value }) => [metric.site, value[1]]).sort();
    assert.deepEqual(rows, [['东区', '3210'], ['西区', '6135']]);
    console.log('Independent VictoriaMetrics read', rows);
  }
  const infoResponse = await request('/api/v1/status/buildinfo');
  const { data: { version } } = await infoResponse.json();
  assert.equal(version, '2.24.0');
  console.log('Compatibility version', version);
  const denied = await request('/api/v1/query?query=gpui_sample', { headers: {} });
  assert.equal(denied.status, 401);
  console.log('Unauthenticated query rejected', denied.status);
  const timestamp = Date.now() - 15000;
  const body = `gpui_sample{site="东区"} 3210 ${timestamp}\ngpui_sample{site="西区"} 6135 ${timestamp}\n`;
  const seed = await request('/api/v1/import/prometheus', { method: 'POST', body });
  assert.equal(seed.status, 204);
  const flush = await request('/internal/force_flush');
  assert.equal(flush.status, 200);
  await verify();
  const log = await workbench({
    engine: 'victoriametrics', username, password, metricsProbe: true,
    metricsReadOnly: mode === 'repaired',
  }, [password, headers.Authorization]);
  await verify();
  assert(log.includes(mode === 'original' ? 'VictoriaMetrics ' + version
    : 'VictoriaMetrics (Prometheus API ' + version + ')'));
});
