import { build } from 'esbuild';
import { join } from 'node:path';

await build({
  absWorkingDir: import.meta.dirname,
  entryPoints: ['gpui.mjs'],
  outfile: 'dist/gpui.js',
  platform: 'browser',
  target: 'es2022',
  format: 'esm',
  bundle: true,
  external: ['react', 'react-reconciler', '@netcatty/plugin-contract'],
  inject: [join(import.meta.dirname, 'experiments/react-source/window-bindings.mjs')],
});

import { writeFile } from 'node:fs/promises';
await writeFile(join(import.meta.dirname, 'dist/gpui.d.ts'), `export * from './hostReconciler.js';
import type { PluginViews, PluginEnvironment, PluginClipboard } from './index.js';
export declare function bindEnvironment(views: PluginViews, environment: PluginEnvironment, clipboard: PluginClipboard): void;
`);
