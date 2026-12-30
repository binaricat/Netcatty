// Initialize only the source series. V1 creates and owns the destination measurement.
import assert from 'node:assert/strict';

const database = 'source_fixture';
const source = [
  'seed a=37i,b=53i,first="before",second="已编辑" 1767225600000000000',
  'seed a=120i,b=222i,first="keep",second="unchanged" 1767312000000000000',
].join('\n');

async function post(config, path, body) {
  assert.equal(config.host, '127.0.0.1');
  const response = await fetch('http://127.0.0.1:' + config.port + path, {
    method: 'POST', body, redirect: 'error', signal: AbortSignal.timeout(5000),
  });
  assert(response.ok, 'InfluxDB fixture request failed');
  if (response.status === 204) return;
  const data = await response.json();
  assert(!data.error && !data.results[0].error, 'InfluxDB fixture query failed');
  return data.results[0].series;
}

export async function preparePoints(config) {
  config.database = database;
  await post(config, '/query', new URLSearchParams({ q: 'CREATE DATABASE ' + database }));
  await post(config, '/write?db=' + database, source);
}

export async function readPoints(config) {
  const series = await post(config, '/query?db=' + database, new URLSearchParams({
    q: 'SELECT current_reading, caption FROM readings',
  }));
  return series?.[0]?.values ?? [];
}

export async function checkPoints(config) {
  assert.deepEqual(await readPoints(config), [['2026-01-02T00:00:00Z', 120, 'keep']]);
}
