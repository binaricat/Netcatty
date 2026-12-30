#!/usr/bin/env node
// node scripts/plugin-baseline/db/graph-package.mjs [v1-database-source]
// NETCATTY_SOURCE_PACKAGES selects the output directory. Reuse identical
// packages only. Set NETCATTY_GRAPH_REFERENCE_ONLY=1 to capture just the UI.
// Uses the sibling SDK preview builder. No build or output inside the V1 tree.
import { spawnSync } from 'node:child_process';
import { constants } from 'node:fs';
import { mkdir, mkdtemp, readFile, rm, writeFile, copyFile, symlink } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { createRequire } from 'node:module';

const here = import.meta.dirname;
const root = resolve(here, '../../..');
const parent = join(root, 'target/plugin-baseline');
const out = resolve(process.env.NETCATTY_SOURCE_PACKAGES || join(parent, 'graph-packages'));
const source = resolve(process.argv[2] || join(root, 'target/v1-design/database'));
const host = resolve(process.env.NETCATTY_HOST_ROOT || join(root, '../netcatty'));
const sdk = join(root, 'packages/plugin-sdk/experiments/react-source');
const id = 'com.binaricat.graph-baseline';
const view = id + '.workbench';
const manifest = {
  manifestVersion: 1, id, name: 'graph-baseline', version: '0.0.1',
  displayName: { en: 'Graph baseline', 'zh-CN': '关系图对照' },
  description: { en: 'Offline test fixture for the original graph canvas.' },
  publisher: 'binaricat', license: 'GPL-3.0-or-later',
  engines: { netcatty: '>=0.0.0', api: '>=0.2.0 <0.3.0' },
  main: { browser: 'browser.js' },
  features: { required: ['views.host-drawn', 'views.vault-pages'] },
  activationEvents: ['onView:' + view],
  permissions: { required: ['views'], optional: [] },
  contributes: { views: [{
    id: view, location: 'vault-page', title: { en: 'Graph', 'zh-CN': '关系图' },
    icon: { kind: 'theme', name: 'database' },
  }] },
};
const hash = async path => createHash('sha256').update(await readFile(path)).digest('hex');
function run(exe, args) {
  const env = { ...process.env, TZ: 'UTC' };
  delete env.ELECTRON_RUN_AS_NODE;
  const child = spawnSync(exe, args, { timeout: 30000, stdio: 'inherit', env });
  if (child.error) throw child.error;
  assert.equal(child.status, 0, args[0] + ' failed');
}

await mkdir(parent, { recursive: true });
await mkdir(out, { recursive: true });
const work = await mkdtemp(join(parent, 'graph-source.'));
try {
  await mkdir(join(work, 'src/ui/components'), { recursive: true });
  const files = [
    'src/ui/components/GraphResultCanvas.tsx', 'src/ui/graphCanvasModel.ts',
    'src/ui/i18n.ts', 'src/style.css', 'LICENSE', 'NOTICE',
  ];
  const hashes = {};
  for (const relative of files) {
    const from = join(source, relative), to = join(work, relative);
    await copyFile(from, to);
    hashes[relative] = await hash(from);
    assert.equal(await hash(to), hashes[relative]);
  }
  await symlink(join(source, 'node_modules'), join(work, 'node_modules'), 'dir');
  await copyFile(join(here, 'graph-fixture.tsx'), join(work, 'src/fixture.tsx'));
  await writeFile(join(work, 'netcatty.plugin.json'), JSON.stringify(manifest, null, 2));
  await writeFile(join(work, 'src/index.tsx'), `
    import { definePlugin } from '@netcatty/plugin-sdk';
    import { registerHostReactView } from '@netcatty/plugin-sdk/host-react';
    import css from './style.css';
    import { GraphFixture } from './fixture';
    export default definePlugin({
      activate(context) {
        context.subscriptions.add(registerHostReactView(context.views, '${view}',
          () => <GraphFixture environment={context.environment} keyboard={${process.env.NETCATTY_GRAPH_KEYBOARD === '1'}} />, css));
      },
    });
  `);
  const pkg = join(out, 'graph.ncpkg');
  const ref = join(out, 'graph-reference');
  await mkdir(ref, { recursive: true });
  if (process.env.NETCATTY_GRAPH_REFERENCE_ONLY !== '1') {
    const staged = join(work, 'graph.ncpkg');
    run(process.execPath, [join(sdk, 'build.mjs'), work, staged]);
    try {
      await copyFile(staged, pkg, constants.COPYFILE_EXCL);
    } catch (error) {
      if (error.code !== 'EEXIST') throw error;
      assert.equal(await hash(pkg), await hash(staged),
        'Different package already exists. Set NETCATTY_SOURCE_PACKAGES to a new directory.');
    }
    await copyFile(staged + '.diagnostics.json', pkg + '.diagnostics.json');
    console.log(pkg, await hash(pkg), view);
    await writeFile(pkg + '.source.json', JSON.stringify({
      package: await hash(pkg), sources: hashes, fixture: await hash(join(work, 'src/fixture.tsx')),
    }, null, 2));
  }
  const load = createRequire(join(host, 'package.json'));
  const entry = join(work, 'src/reference.jsx');
  await copyFile(join(here, 'graph-reference.jsx'), entry);
  await load('esbuild').build({
    entryPoints: [entry],
    outfile: join(work, 'reference.js'),
    bundle: true,
    alias: { 'electron-source': host },
    define: { 'process.env.NODE_ENV': '"production"' },
  });
  await writeFile(join(work, 'index.html'), `<!doctype html>
    <html data-platform="darwin"><head><meta charset="utf-8">
    <meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'">
    <link rel="stylesheet" href="./reference.css">
    <style>html,body,#root{width:100%;height:100%;margin:0;overflow:hidden}</style>
    </head><body><div id="root"></div><script src="./reference.js"></script></body></html>`);
  // macOS can select the monitor profile before the Electron main script runs.
  run(load('electron'), [join(here, 'graph-reference.cjs'), work, ref, '--force-color-profile=srgb']);
} finally {
  await rm(work, { recursive: true, force: true });
}
