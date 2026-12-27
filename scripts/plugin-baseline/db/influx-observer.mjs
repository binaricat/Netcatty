// Optional independent HTTP readbacks during the real GPUI InfluxQL workflow.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { setTimeout as sleep } from 'node:timers/promises';
import { isDeepStrictEqual } from 'node:util';
import { isolated } from './fixtures.mjs';
import { checkPoints, preparePoints, readPoints } from './influx-points.mjs';

const binary = process.env.NETCATTY_TEST_BINARY;
assert(binary && process.env.NETCATTY_SOURCE_PACKAGES, 'Set NETCATTY_TEST_BINARY and NETCATTY_SOURCE_PACKAGES');

await isolated('influxdb', async (config) => {
  assert.equal(config.password, '');
  await preparePoints(config);
  assert.deepEqual(await readPoints(config), []);
  const child = spawn(binary, [
    '--ignored', '--exact', '--nocapture', '--test-threads=1',
    'shell::plugin_settings_tests::source_live::original_workbench',
  ], { timeout: 150000 });
  const done = once(child, 'close');
  let result = '';
  for (const stream of [child.stdout, child.stderr]) {
    stream.setEncoding('utf8').on('data', (chunk) => { result += chunk; });
  }
  child.stdin.end(JSON.stringify(config));
  try {
    const observed = [];
    while (child.exitCode === null && child.signalCode === null) {
      const rows = await readPoints(config);
      if ((rows.length || observed.length) && !isDeepStrictEqual(rows, observed.at(-1))) {
        console.log('Server rows', JSON.stringify(rows));
        observed.push(rows);
      }
      await sleep(25);
    }
    const [status] = await done;
    assert.equal(status, 0, 'GPUI test failed. Run native.mjs influxdb for details.');
    assert(result.includes('test result: ok. 1 passed; 0 failed;'));
    const other = ['2026-01-02T00:00:00Z', 120, 'keep'];
    assert.deepEqual(observed, [
      [['2026-01-01T00:00:00Z', 37, 'before'], other],
      [['2026-01-01T00:00:00Z', 53, '已编辑'], other],
      [other],
    ]);
    await checkPoints(config);
    console.log('Verified InfluxDB create, overwrite, selective deletion and post-exit readback.');
  } finally {
    if (child.exitCode === null && child.signalCode === null) child.kill();
    await done;
  }
});
