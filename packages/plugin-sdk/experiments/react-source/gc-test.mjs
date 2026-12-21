import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { test } from 'node:test';
import { setImmediate, setTimeout } from 'node:timers/promises';

// Node's isolated test runners may drop --expose-gc. Always register the
// check, and require the exact same test to finish in a GC-enabled process.
export function gcTest(file, name, check) {
  test(name, async () => {
    if (typeof globalThis.gc === 'function') return check();
    assert(!process.execArgv.includes('--expose-gc'), 'Node did not enable garbage collection');
    const pattern = '^' + name.replace(/[.*+?^$()|[\]\\]/g, '\\$&') + '$';
    const tap = execFileSync(process.execPath, [
      '--expose-gc', '--test-reporter=tap', '--test-name-pattern=' + pattern, file,
    ], {
      env: { ...process.env, NODE_TEST_CONTEXT: undefined },
      encoding: 'utf8',
      timeout: 20000,
    });
    assert.match(tap, /^# pass 1\r?$/m);
  });
}

// WeakRef targets are kept alive for the turn in which they are observed.
// Check after pending work has run, then give delayed collection a bounded
// grace period under load. A single surviving reference still fails the test.
export async function checkReleased(refs) {
  await setImmediate();
  for (const delay of [0, 10, 40, 100]) {
    if (delay) await setTimeout(delay);
    globalThis.gc();
    await setImmediate();
    globalThis.gc();
    if (!refs.some(ref => ref.deref() !== undefined)) return;
  }
  assert.fail(`${refs.filter(ref => ref.deref() !== undefined).length} of ${refs.length} targets still retained`);
}
