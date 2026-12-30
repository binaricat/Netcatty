// Full two-locale Monitor and connection reference folders. Render archived
// trees with the stock V1 styles. All temporary profiles are isolated.
import { execFileSync } from 'node:child_process';
import { mkdir, mkdtemp, rm, symlink, writeFile } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { runFieldProbe } from './field-reference.mjs';

const [monitor, database] = process.argv.slice(2);
if (!monitor || !database) throw Error('Expected Monitor and connection reference roots');
const root = resolve(import.meta.dirname, '../../..');
const parent = resolve(process.env.NETCATTY_BASELINE_OUT || join(root, 'target/plugin-baseline'));
const locales = process.env.NETCATTY_ELECTRON_PINYIN === '1' ? ['en'] : ['en', 'zh-CN'];
const sourceRoot = dirname;
await mkdir(parent, { recursive: true });
await runFieldProbe('ime', {
  parent, sourceRoot, inputs: locales.map(lang => join(monitor, lang)),
});
const raw = await mkdtemp(join(parent, 'ime-src.'));
try {
  const revision = 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad';
  const repo = process.env.DATABASE_REPO || join(root, '../netcatty-database-plugin');
  const src = join(raw, 'source-database');
  await mkdir(src);
  const input = execFileSync('git', ['-C', repo, 'archive', revision, 'src/style.css', 'assets'], { maxBuffer: 32 << 20 });
  execFileSync('tar', ['-xf', '-', '-C', src], { input });
  await writeFile(join(raw, 'database.revision'), revision);
  const inputs = [];
  for (const lang of locales) {
    const dir = join(raw, lang);
    await mkdir(dir);
    await writeFile(join(dir, 'locale.txt'), lang);
    await symlink(resolve(database, lang, 'database'), join(dir, 'database'), 'dir');
    inputs.push(dir);
  }
  await runFieldProbe('ime', { parent, sourceRoot, plugin: 'database', inputs });
} finally {
  await rm(raw, { recursive: true, force: true });
}
