// Keep the real GPUI workbench open on a fresh, disposable Redis server.
// The executable receives its configuration on stdin. No custom host is accepted.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { once } from 'node:events';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { isolated } from './fixtures.mjs';

const rounds = Number(process.env.NETCATTY_REDIS_CYCLES ?? '100');
assert([100, 300].includes(rounds), 'Choose 100 or 300 Redis cycles');
const binary = process.env.NETCATTY_TEST_BINARY;
const packages = process.env.NETCATTY_SOURCE_PACKAGES;
assert(binary && packages, 'Set NETCATTY_TEST_BINARY and NETCATTY_SOURCE_PACKAGES');
const packageSha256 = createHash('sha256')
  .update(readFileSync(join(packages, 'database.ncpkg')))
  .digest('hex');
const test = 'shell::plugin_settings_tests::source_live::original_workbench';

await isolated('redis', async (config) => {
  assert.equal(config.host, '127.0.0.1');
  assert.equal(config.password, '');
  const started = Date.now();
  const child = spawn(binary, ['--ignored', '--exact', '--nocapture', '--test-threads=1', test], {
    timeout: 420000,
    env: { ...process.env, SEED: '0', TZ: 'UTC' },
  });
  const closed = once(child, 'close');
  const samples = [];
  let summary = '';
  let cycle = 0;
  let allocation;
  let readback = false;
  child.stdout.setEncoding('utf8').on('data', (s) => {
    summary += s;
    process.stderr.write(s);
  });
  child.stdin.end(JSON.stringify({ ...config, monitorCycles: rounds }));
  try {
    for await (const line of createInterface({ input: child.stderr })) {
      console.error(line);
      const usage = /^allocator blocks=(\d+) live=(\d+) reserved=(\d+)$/.exec(line);
      if (usage) {
        allocation = { blocks: +usage[1], liveBytes: +usage[2], reservedBytes: +usage[3] };
      }
      if (line.startsWith('redis-monitor: server listeners 0-1-0-1-0-1,')) readback = true;
      const tick = /^redis cycle (\d+) server=1->0 host=2->1 tree=released$/.exec(line);
      if (!tick) continue;
      assert.equal(+tick[1], ++cycle, 'Skipped or repeated a monitor cycle');
      if (cycle % 10 !== 0) continue;
      if (process.platform === 'darwin') assert(allocation, 'Missing macOS allocator sample');
      const rssKiB = Number(execFileSync('ps', ['-p', String(child.pid), '-o', 'rss='], { encoding: 'utf8' }));
      assert(rssKiB > 0);
      samples.push({ cycle, rssKiB, ...allocation, ms: Date.now() - started });
      allocation = undefined;
    }
    const [status] = await closed;
    assert.equal(status, 0, 'Redis lifecycle test failed');
    assert.match(summary, /test result: ok\. 1 passed; 0 failed;/);
    assert.equal(cycle, rounds);
    assert(readback, 'Missing console readback after the monitor cycles');
    console.log(JSON.stringify({ test, packageSha256, samples }, null, 2));
  } finally {
    if (child.exitCode === null && child.signalCode === null) child.kill();
    await closed;
  }
});
