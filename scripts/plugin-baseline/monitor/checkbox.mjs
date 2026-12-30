// Pass the full Monitor and connection reference folders. As in
// field-reference.mjs, only the temporary capture harness is instrumented.
import { execFileSync } from 'node:child_process';
import { mkdir, mkdtemp, rm, symlink, writeFile } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { runFieldProbe } from './field-reference.mjs';
const root = resolve(import.meta.dirname, '../../..');
const parent = resolve(process.env.NETCATTY_BASELINE_OUT || join(root, 'target/plugin-baseline'));
const [monitor, database] = process.argv.slice(2).map(path => resolve(path).replace(/\/en$/, ''));
if (!(monitor && database)) throw Error('Expected Monitor and connection reference folders');
const languages = ['en', 'zh-CN'];
await mkdir(parent, { recursive: true });
const raw = await mkdtemp(join(parent, 'checkbox-src.'));
try {
  const rev = 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad';
  const src = join(raw, 'source-database');
  await mkdir(src);
  const repo = process.env.DATABASE_REPO || join(root, '../netcatty-database-plugin');
  const input = execFileSync('git', ['-C', repo, 'archive', rev, 'src/style.css', 'assets'], { maxBuffer: 32 << 20 });
  execFileSync('tar', ['-xf', '-', '-C', src], { input });
  await writeFile(join(raw, 'database.revision'), rev);
  const inputs = [];
  for (const locale of languages) {
    const dir = join(raw, locale);
    await mkdir(dir);
    await writeFile(join(dir, 'locale.txt'), locale);
    await symlink(resolve(database, locale, 'database'), join(dir, 'database'), 'dir');
    inputs.push(dir);
  }
  const fleet = await runFieldProbe('checkbox', { parent, sourceRoot: dirname,
    inputs: languages.map(locale => join(monitor, locale)) });
  const forms = await runFieldProbe('checkbox', { parent, sourceRoot: dirname, plugin: 'database', inputs });
  await writeFile(join(parent, 'checkbox-sources.json'), JSON.stringify({ fleet, forms }, null, 2));
  if (process.env.NETCATTY_CHECKBOX_TARGET) {
    const host = process.env.NETCATTY_HOST_ROOT || join(root, '../netcatty');
    const { ELECTRON_RUN_AS_NODE: unused, ...env } = process.env;
    execFileSync(join(host, 'node_modules/.bin/electron'), [
      join(import.meta.dirname, 'checkbox-compare.cjs'),
      fleet, forms, process.env.NETCATTY_CHECKBOX_TARGET,
    ], { stdio: 'inherit', env: { ...env, NETCATTY_CHECKBOX_PROFILE: raw }, timeout: 30000 });
  }
} finally {
  await rm(raw, { recursive: true, force: true });
}
