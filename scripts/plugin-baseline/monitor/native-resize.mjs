// Run against the two-locale output from resize.mjs.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const root = resolve(import.meta.dirname, '../../..');
const host = resolve(process.env.NETCATTY_HOST_ROOT || join(root, '../netcatty'));
const [binary, packages, reference] = process.argv.slice(2).map((name) => resolve(name));
assert(reference, 'Supply a test binary, source packages directory, and resize.mjs reference directory');
const parent = join(root, 'target/plugin-baseline');
mkdirSync(parent, { recursive: true });
const output = mkdtempSync(join(parent, 'native-resize.'));
console.log('Output', output);
const digest = (file) => createHash('sha256').update(readFileSync(file)).digest('hex');
const pkg = join(packages, 'monitor.ncpkg');
const before = digest(pkg);
function run(executable, args, env) {
  const result = spawnSync(executable, args, {
    cwd: root,
    env: { ...process.env, ...env },
    stdio: 'inherit',
    timeout: 90000,
  });
  if (result.error) throw result.error;
  assert.equal(result.status, 0, executable + ' failed');
}
for (const lang of ['en', 'zh-CN']) {
  const folder = join(output, lang);
  mkdirSync(folder);
  for (const width of ['1100', '760']) {
    for (const theme of ['light', 'dark']) {
      run(binary, ['--ignored', 'native_plugin_viewport', '--test-threads=1'], {
        NETCATTY_SOURCE_PACKAGES: packages,
        NETCATTY_BASELINE_OUT: folder,
        NETCATTY_BASELINE_LOCALE: lang,
        NETCATTY_BASELINE_PLUGIN: 'monitor',
        NETCATTY_BASELINE_RESIZE: '1',
        NETCATTY_BASELINE_EPOCH_MS: '1797681600000',
        NETCATTY_BASELINE_WIDTH: width,
        NETCATTY_BASELINE_THEME: theme,
        TZ: 'UTC',
        SEED: '0',
      });
    }
  }
}
assert.equal(digest(pkg), before, 'Monitor archive changed');
writeFileSync(join(output, 'package.json'), JSON.stringify({ sha256: before, reference }, null, 2) + '\n');
run(join(host, 'node_modules/.bin/electron'), [
  join(import.meta.dirname, 'check-resize.cjs'),
  reference,
  output,
]);
