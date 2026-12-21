// The ordinary Electron V1 build, using the same source as the native target.
import { cp, mkdir, mkdtemp, rm } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { build } from 'esbuild';
import { packPlugin } from '@netcatty/plugin-cli';

const source = import.meta.dirname;
const output = resolve(process.argv[2] ?? join(source, '../dist/source-notebook.ncpkg'));
await mkdir(dirname(output), { recursive: true });
const stage = await mkdtemp(output + '.staging-');
try {
  for (const file of ['netcatty.plugin.json', 'LICENSE', 'README.md']) {
    await cp(join(source, file), join(stage, file));
  }
  await build({
    entryPoints: [join(source, 'src/index.tsx')],
    outfile: join(stage, 'browser.js'),
    bundle: true,
    jsx: 'automatic',
    target: 'es2022',
    platform: 'browser',
    format: 'esm',
    minify: true,
    loader: { '.css': 'text' },
    define: { 'process.env.NODE_ENV': '"production"' },
  });
  await packPlugin(stage, output);
} finally {
  await rm(stage, { recursive: true, force: true });
}
