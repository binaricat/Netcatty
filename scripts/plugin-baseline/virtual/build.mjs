// Build a standalone test plugin in a fresh target folder. No user profile.
import { copyFile, mkdir, mkdtemp, readFile, writeFile } from 'node:fs/promises';
import { resolve, join } from 'node:path';
import { execFileSync } from 'node:child_process';

const root = resolve(import.meta.dirname, '../../..');
const host = resolve(process.env.NETCATTY_HOST_ROOT || root);
const sample = join(host, 'examples/plugins/source-notebook');
const parent = join(root, 'target/plugin-baseline');
await mkdir(parent, { recursive: true });
const out = await mkdtemp(join(parent, 'virtual.'));
const source = join(out, 'plugin');
await mkdir(join(source, 'src'), { recursive: true });
const id = 'com.netcatty.virtual-sample';
const view = { id: id + '.vault', title: 'Calendar', location: 'vault-page' };
const manifest = {
  ...JSON.parse(await readFile(join(sample, 'netcatty.plugin.json'), 'utf8')),
  id, name: 'virtual-sample', displayName: 'Calendar',
  description: 'A bookshelf and a weekly calendar with no external data.',
  activationEvents: ['onView:' + view.id], contributes: { views: [view] },
};
await writeFile(join(source, 'netcatty.plugin.json'), JSON.stringify(manifest));
await copyFile(join(sample, 'LICENSE'), join(source, 'LICENSE'));
await copyFile(join(import.meta.dirname, 'fixture.tsx'), join(source, 'src/index.tsx'));
execFileSync(process.execPath, [
  join(host, 'packages/plugin-sdk/experiments/react-source/build.mjs'), source, join(out, 'virtual.ncpkg'),
], { stdio: ['ignore', 2, 2] });
console.log(out);
