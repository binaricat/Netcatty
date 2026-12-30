// Optional independent server observation of the original GPUI query tab.
// Like check.mjs, run with node --import tsx from the V1 database checkout.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { isolated } from './fixtures.mjs';

const { createDriverAsync } = await import(resolve('src/drivers/lazyFactory.ts'));
const binary = process.env.NETCATTY_TEST_BINARY;
assert(binary && process.env.NETCATTY_SOURCE_PACKAGES, 'Set NETCATTY_TEST_BINARY and NETCATTY_SOURCE_PACKAGES');

const sessions = `SELECT pid::text, state, wait_event, query FROM pg_stat_activity
  WHERE datname = current_database() AND pid <> pg_backend_pid() AND backend_type = 'client backend'`;

function phase(sql, state, wait) {
  if (sql.startsWith("SELECT CONCAT('before-'")) return 'before';
  if (sql.startsWith('SELECT pg_sleep(') && state === 'active' && wait === 'PgSleep') return 'sleep';
  if (sql.startsWith("SELECT CONCAT('after-'")) return 'after';
  // The schema refresh can follow CREATE faster than the polling interval.
  // Also recognize the workbench's subsequent reads and writes on that table.
  if (/^(CREATE TABLE|INSERT INTO|SELECT title FROM|UPDATE|DELETE FROM) gpui_sample\b/.test(sql)) {
    return 'crud';
  }
}

await isolated('postgres', async (config, transport, assertReleased) => {
  assert.equal(config.host, '127.0.0.1');
  const driver = await createDriverAsync('postgres');
  try {
    const info = await driver.connect(config, transport);
    console.log('PostgreSQL', info.serverVersion);
    const child = spawn(binary, [
      '--ignored', '--exact', '--nocapture', '--test-threads=1',
      'shell::plugin_settings_tests::source_live::original_workbench',
    ], { timeout: 150000 });
    const done = once(child, 'close');
    let result = '';
    for (const stream of [child.stdout, child.stderr]) {
      stream.setEncoding('utf8').on('data', (chunk) => { result += chunk; });
    }
    child.stdin.end(JSON.stringify({ ...config, cancelProbe: true }));
    try {
      const phases = new Map();
      while (child.exitCode === null && child.signalCode === null) {
        const { results } = await driver.query(sessions);
        for (const [pid, state, wait, sql] of results[0].rows) {
          const step = phase(sql, state, wait);
          if (!step) continue;
          if (phases.has(step)) {
            assert.equal(phases.get(step), pid, 'Backend changed during ' + step);
            continue;
          }
          phases.set(step, pid);
          console.log(new Date().toISOString(), step, pid, state, wait);
        }
        await sleep(20);
      }
      const [status] = await done;
      assert.equal(status, 0, 'GPUI test failed. Run native.mjs with NETCATTY_LIVE_CANCEL=1 for details.');
      assert(result.includes('test result: ok. 1 passed; 0 failed;'));
      assert(result.includes('cancel-query: postgres server acknowledged'));
      assert.deepEqual([...phases.keys()], ['before', 'sleep', 'after', 'crud']);
      assert.equal(new Set(phases.values()).size, 1, 'The server session changed');
      assert(result.includes(`waiting for after-${phases.get('sleep')}-713`), 'Different session in GPUI');
      const { results } = await driver.query(sessions);
      assert.equal(results[0].rows.length, 0, 'Server retained a workbench client');
      console.log('Same session across cancellation and recovery. No clients left except this observer.');
    } finally {
      if (child.exitCode === null && child.signalCode === null) child.kill();
      await done;
    }
  } finally {
    await driver.close();
    assertReleased();
  }
});
