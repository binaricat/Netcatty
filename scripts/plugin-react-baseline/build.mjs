import { build } from 'vite';
import react from '@vitejs/plugin-react';
import tailwind from '@tailwindcss/vite';
import { resolve, join } from 'node:path';
import { readFile, symlink, writeFile, mkdtemp, mkdir, rm } from 'node:fs/promises';
import { spawnSync } from 'node:child_process';
import electron from 'electron';

const root = resolve(import.meta.dirname, '../..');
const [source, fixtures, output] = process.argv.slice(2).map((p) => resolve(p));
if (!output) throw new Error('Expected source, fixture directory and output directory');
await mkdir(output, { recursive: true });
const temp = await mkdtemp(join(output, '.capture-'));
try {
  const dist = join(temp, 'dist');
  await build({
    root,
    base: './',
    configFile: false,
    publicDir: false,
    logLevel: 'error',
    plugins: [react(), tailwind()],
    resolve: { alias: { '@': root } },
    build: {
      outDir: dist,
      cssCodeSplit: false,
      commonjsOptions: { include: [/node_modules/, /\.cjs$/] },
      rollupOptions: {
        input: join(import.meta.dirname, 'surface.jsx'),
        output: { entryFileNames: 'surface.js', assetFileNames: '[name][extname]' },
      },
    },
  });
  await symlink(join(root, 'public/monaco'), join(dist, 'monaco'));
  // The isolated page loads index.css but not the boot variables declared
  // in index.html. Share the product radius without executing its scripts.
  const html = await readFile(join(root, 'index.html'), 'utf8');
  const radii = [...html.matchAll(/--radius:\s*([\d.]+(?:px|rem));/g)].map(match => match[1]);
  if (radii.length !== 2 || radii[0] !== radii[1]) throw Error('Check the app theme radii');
  await writeFile(
    join(dist, 'index.html'),
    `<!doctype html><html data-platform="darwin"><head>
  <meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'self'; style-src 'self' 'unsafe-inline'; img-src data:; font-src 'self' data:; worker-src 'self' blob:; connect-src 'none'">
  <link rel="stylesheet" href="./style.css"><style>:root{--radius:${radii[0]}}html,body,#root{width:100%;height:100%;margin:0;overflow:hidden}*{animation:none!important;transition:none!important;caret-color:transparent!important}</style>
  </head><body><div id="root"></div><script type="module" src="./surface.js"></script></body></html>`,
  );
  const env = { ...process.env, TZ: 'UTC' };
  delete env.ELECTRON_RUN_AS_NODE;
  const result = spawnSync(
    electron,
    // On macOS Electron can initialize the display profile before the main
    // script runs. Set it on launch, after the positional script arguments.
    [join(import.meta.dirname, 'capture.cjs'), temp, source, fixtures, output, '--force-color-profile=srgb'],
    { env, stdio: 'inherit', timeout: 240000 },
  );
  if (result.status !== 0) throw result.error ?? new Error('Capture failed ' + result.status);
} finally {
  await rm(temp, { recursive: true, force: true });
}
