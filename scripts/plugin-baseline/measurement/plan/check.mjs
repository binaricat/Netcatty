// From the GPUI root, with the sibling Electron dependencies installed:
// NETCATTY_TEST_BINARY="$PWD/target/plugin-baseline/test299" node scripts/plugin-baseline/measurement/plan/check.mjs [v1-database-source]
// Optionally set NETCATTY_BASELINE_OUT (parent), NETCATTY_HOST_ROOT.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFile, mkdir, mkdtemp, readFile, writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { join, resolve } from 'node:path';
import { widths, themes } from './score.cjs';

const root = resolve(import.meta.dirname, '../../../..');
const source = resolve(process.argv[2] || join(root, 'target/v1-design/database'));
const host = resolve(process.env.NETCATTY_HOST_ROOT || join(root, '../netcatty'));
const require = createRequire(join(host, 'package.json'));
assert(process.env.NETCATTY_TEST_BINARY, 'set NETCATTY_TEST_BINARY to a GPUI test build');
const binary = resolve(process.env.NETCATTY_TEST_BINARY);

// Only the pinned V1 markup and stylesheet are used. Both sides consume the
// same offline model. This does not exercise a database connection or a driver.
const component = 'src/ui/components/SqlQueryTab.tsx';
const hashes = {
  'netcatty.plugin.json': 'af5ca25b1bb0bac953a351560d1aab1924230d9f81b428868073232e793bc934',
  [component]: '646a712cdff214eeae776e21217534c51a49c425342586ef4fa7404d58a2c8e0',
  'src/style.css': 'a029b61a602444539ffb78a05910313cf56a7113913dc32b3017c5339d0ed10a',
  LICENSE: 'f519491764d4e286c746f6d4605a2bbe4896c4a1155e3cc368541211c11546a6',
  NOTICE: '43194a527efb1eb507dd2177688b52dae67752202302803639974cad3d777443',
};
const hash = data => createHash('sha256').update(data).digest('hex');
const files = {};
for (const [path, sha] of Object.entries(hashes)) {
  files[path] = await readFile(join(source, path));
  assert.equal(hash(files[path]), sha, 'Unexpected Database V1 source: ' + path);
}
const fragment = files[component].toString().split('\n').slice(89, 155).join('\n') + '\n';
assert.equal(hash(fragment), '32cea9ae128e1e4ae9d7e65fe28ac7b3575fd03f54f90dde740f0e4778fbc1d2');

const parent = resolve(process.env.NETCATTY_BASELINE_OUT || join(root, 'target/plugin-baseline'));
await mkdir(parent, { recursive: true });
const out = await mkdtemp(join(parent, 'plan.'));
console.log(out);
const author = join(out, 'author');
const electron = join(out, 'electron');
const packages = join(out, 'native/packages');
for (const dir of [join(author, 'src'), packages, join(electron, 'profile')]) await mkdir(dir, { recursive: true });
for (const path of ['LICENSE', 'NOTICE']) await writeFile(join(author, path), files[path]);
// Reuse the existing viewport test's Swap / Updated action and view identifier.
const harness = resolve(import.meta.dirname, '../../typography');
for (const path of ['reference.tsx', 'src/index.tsx']) await copyFile(join(harness, path), join(author, path));
const manifest = JSON.parse(await readFile(join(harness, 'netcatty.plugin.json'), 'utf8'));
manifest.license = JSON.parse(files['netcatty.plugin.json']).license;
manifest.description = 'Offline V1 markup measurement';
await writeFile(join(author, 'netcatty.plugin.json'), JSON.stringify(manifest));
await writeFile(join(author, 'src/example.tsx'), `
import { useState } from 'react';
${fragment}
export function Example() {
  const [changed, swap] = useState(false);
  const rootCost = changed ? 10000000000 : 100;
  const node = {
    id: 'root', nodeType: 'Sort', totalCost: rootCost,
    planRows: changed ? 123456789 : 42, actualRows: 35, actualTimeMs: 1.88,
    children: [
      {id: 'scan', nodeType: 'Heap Scan', totalCost: changed ? 5900000000 : 24, children: []},
      {id: 'join', nodeType: 'Hash Join', totalCost: changed ? 6000000000 : 25, planRows: 123456789, children: []},
      {id: 'seek', nodeType: 'Index Scan', totalCost: changed ? undefined : 0, children: []},
      {id: 'missing', nodeType: 'Result', actualRows: 8, children: []},
    ],
  };
  return <section className="ndb-workbench proof">
    {${JSON.stringify(widths)}.map(w =>
      <div key={w} style={{width:w}} className="ndb-explain-scroll">
        <ExplainTreeNode node={node} rootCost={rootCost} />
      </div>
    )}
    <button style={{height:24}} title="Swap" onClick={() => swap(!changed)}>Swap</button>
    <span style={{height:20}}>{changed ? 'Updated' : 'Ready'}</span>
  </section>
}
`);
// Only the probe palette is fixed. The actual card, row, bar and text rules
// and the entire recursive V1 renderer above come from the frozen package.
await writeFile(join(author, 'src/style.css'), files['src/style.css'] + `
.ndb-workbench.proof {background:#fff;--background:0 0% 100%;--muted:0 0% 40%;--muted-foreground:220 12% 24%;--destructive:0 100% 50%;--foreground:220 10% 20%;--border:0 30% 50%;--font-mono:"JetBrains Mono",monospace;}
`);

async function run(dir, program, args, env = {}) {
  const home = join(dir, 'home'), temp = join(dir, 'tmp');
  for (const path of [home, temp]) await mkdir(path, { recursive: true });
  const child = spawnSync(program, args, {
    cwd: root, timeout: 60000, stdio: 'inherit',
    env: {
      ...process.env, ELECTRON_RUN_AS_NODE: undefined, HOME: home, TMPDIR: temp,
      XDG_CONFIG_HOME: home, XDG_CACHE_HOME: home, XDG_DATA_HOME: home, TZ: 'UTC', SEED: '0', ...env,
    },
  });
  if (child.error) throw child.error;
  assert.equal(child.status, 0, program + ' failed');
}
const pkg = join(packages, 'typography.ncpkg');
await run(packages, process.execPath, [join(root, 'packages/plugin-sdk/experiments/react-source/build.mjs'), author, pkg]);
await writeFile(join(out, 'source.json'), JSON.stringify({
  source, version: '0.3.6', revision: 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad', hashes,
  component, lines: [90, 155], fragmentSha256: hash(fragment), binary, host,
  packageSha256: hash(await readFile(pkg)),
}, null, 2));
for (const theme of themes) {
  const dir = join(out, 'native', theme);
  await run(dir, binary, ['--ignored', '--test-threads=1', '--nocapture', 'native_plugin_viewport'], {
    NETCATTY_SOURCE_PACKAGES: packages, NETCATTY_BASELINE_OUT: dir,
    NETCATTY_BASELINE_PLUGIN: 'typography', NETCATTY_BASELINE_WIDTH: '760',
    NETCATTY_BASELINE_THEME: theme, NETCATTY_BASELINE_LOCALE: 'en',
  });
}

await require('esbuild').build({
  entryPoints: [join(author, 'reference.tsx')], nodePaths: [join(host, 'node_modules')],
  jsx: 'automatic', bundle: true, outfile: join(electron, 'reference.js'),
  define: { 'process.env.NODE_ENV': '"production"' },
});
for (const name of ['JetBrainsMono-Regular.ttf', 'JetBrainsMono-Bold.ttf', 'JetBrainsMono-OFL.txt']) {
  await copyFile(join(root, 'app/assets/fonts', name), join(electron, name));
}
await writeFile(join(electron, 'index.html'), `<!doctype html><meta charset="utf-8">
<link rel="stylesheet" href="reference.css"><style>
@font-face{font-family:"JetBrains Mono";src:url("JetBrainsMono-Regular.ttf")}
@font-face{font-family:"JetBrains Mono";font-weight:700;src:url("JetBrainsMono-Bold.ttf")}
html,body,#mount {height:100%;--font-mono:"JetBrains Mono",monospace;}
</style><body style="margin:0;font-family:system-ui"><div id="mount"></div><script src="reference.js"></script>`);
await run(electron, require('electron'), ['--user-data-dir=' + join(electron, 'profile'),
  '--force-device-scale-factor=2', join(import.meta.dirname, 'reference.cjs'), out]);
