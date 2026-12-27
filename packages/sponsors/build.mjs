import { build } from 'esbuild';
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
const read = (file) => readFileSync(file, 'utf8');
mkdirSync('dist', { recursive: true });
await build({
  entryPoints: ['admin.jsx'],
  bundle: true,
  jsx: 'automatic',
  minify: true,
  legalComments: 'eof',
  target: 'es2022',
  outfile: 'dist/admin.js',
  loader: { '.png': 'dataurl', '.svg': 'dataurl' },
  define: { 'process.env.NODE_ENV': '"production"' },
});
const html = read('admin.html')
  .replace('/*STYLES*/', () => read('dist/admin.css'))
  .replace('/*APP*/', () => read('dist/admin.js').replaceAll('</script', '<\\/script'));
writeFileSync('dist/admin.html', html);
await build({
  entryPoints: ['worker.mjs'],
  bundle: true,
  format: 'esm',
  platform: 'browser',
  target: 'es2022',
  minify: true,
  loader: { '.html': 'text' },
  outfile: 'dist/worker.js',
});
