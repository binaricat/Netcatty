import { build } from 'esbuild';
import { fileURLToPath, URL } from 'node:url';
await build({ entryPoints: [fileURLToPath(new URL('./src/index.tsx', import.meta.url))], outfile: fileURLToPath(new URL('./dist/index.js', import.meta.url)), bundle: true, platform: 'browser', format: 'esm',
  define: { 'process.env.NODE_ENV': '"production"' }, minify: true });
