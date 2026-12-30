// Compare against the real Electron grid. No Netcatty profile or database.
import { execFileSync } from 'node:child_process';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { join, resolve } from 'node:path';

const here = import.meta.dirname;
const root = resolve(here, '../../..');
const host = resolve(process.env.NETCATTY_HOST_ROOT || join(root, '../netcatty'));
const load = createRequire(join(host, 'package.json'));
const parent = join(root, 'target/plugin-baseline');
await mkdir(parent, { recursive: true });
const out = await mkdtemp(join(parent, 'wheel-reference.'));
const work = join(out, 'work');
await mkdir(join(work, 'profile'), { recursive: true });
try {
  const source = join(host, 'components/plugins/primitives/PluginDataGrid.tsx');
  // Build only the component's utility classes. No stale dist/ assets,
  // application entry point, user styles, remote fonts or network access.
  const compiler = await load('tailwindcss').compile(await readFile(load.resolve('tailwindcss/index.css'), 'utf8'));
  const names = (await readFile(source, 'utf8')).split(/[\s'"`<>]+/);
  await writeFile(join(work, 'grid.css'), compiler.build(names));
  await load('esbuild').build({
    entryPoints: [join(here, 'wheel-reference.jsx')],
    alias: { 'electron-grid': source },
    nodePaths: [join(host, 'node_modules')],
    bundle: true,
    define: { 'process.env.NODE_ENV': '"production"' },
    outfile: join(work, 'grid.js'),
  });
  await writeFile(join(work, 'index.html'), `<!doctype html>
    <meta charset="utf-8">
    <meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'">
    <link rel="stylesheet" href="./grid.css">
    <div id="root" style="width:600px;height:260px"></div>
    <div id="outer" style="position:absolute;left:610px;top:0;width:160px;height:110px;overflow-y:auto;overflow-x:hidden">
      <div id="inner" style="width:120px;height:90px;overflow:auto"><div style="width:360px;height:270px"></div></div>
      <div style="height:300px"></div>
    </div>
    <script src="./grid.js"></script>`);
  const trace = execFileSync(load('electron'), [join(here, 'wheel-reference.cjs'), work], {
    encoding: 'utf8', timeout: 60000, stdio: ['ignore', 'pipe', 'inherit'],
  });
  await writeFile(join(out, 'trace.log'), trace);
  console.log(out, trace);
} finally {
  await rm(work, { recursive: true, force: true });
}
