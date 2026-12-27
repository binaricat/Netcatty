// Force a real server-side disconnect in a newly created loopback-only fixture.
// Run from the original V1 checkout with node --import tsx, like postgres-cancel.mjs.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { isolated } from './fixtures.mjs';

const { createDriverAsync } = await import(resolve('src/drivers/lazyFactory.ts'));
const binary = process.env.NETCATTY_TEST_BINARY;
const inspectLeaks = process.env.NETCATTY_NATIVE_LEAKS === '1';
if (inspectLeaks) assert.equal(process.platform, 'darwin', 'Native leaks checks require macOS');
assert(binary && process.env.NETCATTY_SOURCE_PACKAGES, 'Set NETCATTY_TEST_BINARY and NETCATTY_SOURCE_PACKAGES');

await isolated('postgres', async (config, transport, assertReleased) => {
  assert.equal(config.host, '127.0.0.1');
  assert.equal(config.database, 'probe');
  const driver = await createDriverAsync('postgres');
  const rows = async sql => (await driver.query(sql)).results[0].rows;
  const clients = () => rows(`SELECT pid::text, state, wait_event, query, backend_xid IS NOT NULL
    FROM pg_stat_activity
    WHERE datname = current_database() AND pid <> pg_backend_pid() AND backend_type = 'client backend'`);
  const saved = () => rows('SELECT title FROM gpui_recovery ORDER BY id');

  try {
    const info = await driver.connect(config, transport);
    console.log('PostgreSQL', info.serverVersion);
    assert.deepEqual(await clients(), []);
    const child = spawn(inspectLeaks ? '/usr/bin/leaks' : binary, [
      ...(inspectLeaks ? ['--atExit', '--', binary] : []),
      '--ignored', '--exact', '--nocapture', '--test-threads=1',
      'shell::plugin_settings_tests::source_live::original_workbench',
    ], { timeout: 150000 });
    const done = once(child, 'close');
    let result = '';
    for (const stream of [child.stdout, child.stderr]) {
      stream.setEncoding('utf8').on('data', (chunk) => { result += chunk; });
    }
    child.stdin.end(JSON.stringify({ ...config, reconnectProbe: true }));
    try {
      const killed = new Set();
      let lastClient;
      while (child.exitCode === null && child.signalCode === null) {
        const sessions = await clients();
        assert(sessions.length <= 1, 'Extra workbench connections during recovery');
        for (const [pid, state, wait, sql, hasWrite] of sessions) {
          if (killed.has(pid)) continue;
          if (pid !== lastClient) {
            assert(!lastClient || killed.has(lastClient), 'Unexpected change of backend');
            console.log('Workbench connected:', pid);
            lastClient = pid;
          }
          const cycle = killed.size + 1;
          if (state !== 'active' || wait !== 'PgSleep' || sql !== `SELECT pg_sleep(30) AS gpui_reconnect_${cycle}`) continue;
          assert.equal(hasWrite, true, 'Expected a transaction with uncommitted writes');
          assert.match(pid, /^[1-9]\d*$/);
          assert.deepEqual(await saved(), [[`saved-${cycle - 1}`]]);
          assert.deepEqual(await rows(`SELECT pg_terminate_backend(${pid}, 1000)`), [[true]]);
          killed.add(pid);
          console.log('Terminated sleeping backend with pending write:', pid, 'cycle:', cycle);
        }
        await sleep(20);
      }
      const [status] = await done;
      assert.equal(status, 0, 'GPUI test failed');
      assert.match(result, /test result: ok\. 1 passed; 0 failed;/);
      if (inspectLeaks) {
        const summary = result.match(/^Process [0-9]+: 0 leaks for 0 total leaked bytes\.$/m);
        assert(summary, 'Missing clean leaks report');
        if (result.includes('security restrictions')) console.warn('macOS restricted process inspection');
        console.log(summary[0]);
      }
      assert.equal(killed.size, 3);
      assert.match(result, /running DELETE FROM gpui_sample WHERE id=1/);
      assert(!killed.has(lastClient));
      assert.deepEqual(await saved(), [['saved-3']]);
      assert.deepEqual(await clients(), []);
      console.log(result.split('\n').filter(line => line.startsWith('reconnected ')).join('\n'));
      console.log('Final write saved-3 independently verified, subsequent CRUD passed. No workbench clients remain.');
    } catch (error) {
      console.error(result.replaceAll(config.password, '[redacted]'));
      throw error;
    } finally {
      if (child.exitCode === null && child.signalCode === null) child.kill();
      await done;
    }
  } finally {
    await driver.close();
    assertReleased();
  }
});
