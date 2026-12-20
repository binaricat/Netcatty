// Experimental source compatibility probe. Run only on trusted, unpacked sources.
import { viewOperations } from './view-operations.mjs';
import { guardAttributes } from './compile-attributes.mjs';
import { build } from 'esbuild';
import { compileRules } from './style.mjs';
import { auditSources } from './audit.mjs';
import { classUsage } from './audit-classes.mjs';
import { formatReleaseFailure, partitionDiagnostics } from './release-gate.mjs';
import { cp, mkdtemp, readFile, realpath, rm, stat, writeFile } from 'node:fs/promises';
import { dirname, isAbsolute, join, resolve, relative, sep } from 'node:path';
import { packPlugin } from '../../../plugin-cli/dist/index.js';

const here = import.meta.dirname;
const [rawSource, dest] = process.argv.slice(2, 4).map((s) => resolve(s));
const mode = process.argv[4] ?? '--preview';
if (!['--preview', '--release'].includes(mode) || process.argv.length > 5)
  throw new Error('Expected --preview or --release');
if (!rawSource || !dest || !dest.endsWith('.ncpkg'))
  throw new Error('Usage: node build.mjs <project> <new-output.ncpkg>');
const source = await realpath(rawSource);

// Opt-in only for deterministic test packages. Keep monotonic time running for animations.
const epoch = process.env.NETCATTY_BASELINE_EPOCH_MS;
if (epoch !== undefined && !Number.isSafeInteger(Number(epoch))) throw new Error('Invalid test epoch');
if (epoch !== undefined && mode === '--release') throw new Error('Fixed clock is preview-only');
// A fixed-clock screenshot can outlast its own frame when the machine is
// busy. Scale JS delays together in disposable preview fixtures only.
// Zero-delay jobs, host deadlines, cancellation and timer quotas stay intact.
const timerScale = Number(process.env.NETCATTY_BASELINE_TIMER_SCALE ?? 1);
if (!Number.isInteger(timerScale) || timerScale < 1 || timerScale > 10)
  throw new Error('Invalid test timer scale');
if (timerScale !== 1 && (mode !== '--preview' || epoch === undefined))
  throw new Error('Scaled timers require a fixed-clock preview');
const timers = timerScale !== 1
  ? ['setTimeout', 'setInterval'].map(name =>
      `const ${name} = (fn, ms = 0, ...args) => globalThis.${name}(fn, ms * ${timerScale}, ...args);`
    ).join('\n')
  : '';
const banner =
  epoch === undefined
    ? undefined
    : {
        // esbuild prepends this to every chunk. A lazy import must preserve
        // the fixture's advancing Date.now and avoid chaining Date subclasses.
        js: `if (!globalThis.Date[Symbol.for('netcatty.baselineClock')]) {
  globalThis.Date = class extends globalThis.Date {
    static [Symbol.for('netcatty.baselineClock')] = true;
    static now() { return ${Number(epoch)}; }
    constructor(...args) { super(...(args.length ? args : [${Number(epoch)}])); }
  };
}
  ${timers}`,
      };
const manifest = JSON.parse(await readFile(join(source, 'netcatty.plugin.json'), 'utf8'));

// Prefer author sources to an earlier build. Plain JS plugins may already
// ship their source at the browser entry declared in the manifest.
async function sourceEntry() {
  let entry = 'src/index.tsx';
  try {
    await stat(join(source, entry));
  } catch (error) {
    if (error.code !== 'ENOENT') throw error;
    entry = manifest.main?.browser;
    if (typeof entry !== 'string' || isAbsolute(entry)) throw new Error('Missing browser source');
  }
  const file = await realpath(resolve(source, entry));
  const local = relative(await realpath(source), file);
  if (!local || local === '..' || local.startsWith('..' + sep) || isAbsolute(local) || !(await stat(file)).isFile())
    throw new Error('Browser source must be a file in the plugin directory');
  return './' + local.split(sep).join('/');
}
const entry = await sourceEntry();

const operations = viewOperations(await readFile(join(here, '../../src/index.ts'), 'utf8'));
const diagnostics = [];
const guarded = new Map();
const classes = classUsage();
const reactRoot = resolve(here, '../../../../node_modules/react');

// The output directory is supplied by the test runner. Never change source files.
const pkg = await mkdtemp(dest + '.staging-');
try {
  const { metafile } = await build({
    absWorkingDir: source,
    banner,
    entryPoints: { browser: 'source-probe:entry' },
    outdir: pkg,
    bundle: true,
    splitting: true,
    format: 'esm',
    platform: 'browser',
    inject: [join(here, 'window-bindings.mjs')],
    target: 'es2022',
    jsx: 'automatic',
    jsxImportSource: 'source-probe',
    minify: true,
    legalComments: 'eof',
    chunkNames: 'chunks/[name]-[hash]',
    metafile: true,
    alias: {
      'source-probe/data-attributes': join(here, 'data-attributes.mjs'),
      'source-probe/checked-transform': join(here, 'checked-transform.mjs'),
      'source-probe/checked-length': join(here, 'checked-length.mjs'),
      'source-probe/jsx-runtime': join(here, 'runtime.mjs'),
      'source-probe/tool-views': join(here, 'tool-views.mjs'),
      '@netcatty/plugin-sdk/host-react': join(here, 'runtime.mjs'),
    },
    define: { 'process.env.NODE_ENV': '"production"' },
    plugins: [
      {
        name: 'source-probe',
        setup(b) {
          b.onResolve({ filter: /^source-probe:entry$/ }, () => ({
            path: 'entry',
            namespace: 'source-entry',
          }));
          b.onLoad({ filter: /.*/, namespace: 'source-entry' }, () => ({
            resolveDir: source,
            contents: `import plugin from ${JSON.stringify(entry)};
              import { withToolViews } from 'source-probe/tool-views';
              import { bindEnvironment } from 'source-probe/jsx-runtime';
              export default { ...plugin, activate(context) {
                const api = withToolViews(context);
                bindEnvironment(api.views, api.environment, api.clipboard, api, ${JSON.stringify(operations)});
                return plugin.activate(api);
              } };`,
          }));
          b.onResolve({ filter: /^@netcatty\/plugin-sdk$/ }, () => ({ path: join(here, '../../dist/index.js') }));
          b.onResolve({ filter: /^react$/ }, ({ importer }) => ({
            path: importer.startsWith(join(source, 'src') + sep)
              ? join(here, 'author-react.mjs')
              : join(reactRoot, 'index.js'),
          }));
          b.onResolve({ filter: /^react\/jsx-runtime$/ }, () => ({ path: join(here, 'runtime.mjs') }));
          b.onLoad({ filter: /\.[jt]sx$/, namespace: 'file' }, async ({ path }) => {
            if (!path.startsWith(join(source, 'src') + sep)) return;
            const file = relative(source, path).split(sep).join('/');
            const original = await readFile(path, 'utf8');
            const compiled = guardAttributes(file, original, manifest.engines.api);
            if (!compiled) return;
            guarded.set(file, { original, sites: compiled.sites, transforms: compiled.transforms, data: compiled.data, staticChecks: compiled.staticChecks });
            return {
              contents: compiled.contents,
              loader: path.endsWith('.tsx') ? 'tsx' : 'jsx',
              resolveDir: dirname(path),
            };
          });
          b.onLoad({ filter: /\.css$/ }, async ({ path }) => ({
            // Parse static data as JSON, avoiding thousands of JavaScript object
            // expressions in the plugin's cold-start compilation path.
            contents:
              'export default JSON.parse(' +
              JSON.stringify(
                JSON.stringify(
                  compileRules(await readFile(path, 'utf8'), relative(source, path), diagnostics, classes),
                ),
              ) +
              ');',
            loader: 'js',
          }));
          // Preserve the browser-only boundary of the SQLite dependency.
          b.onResolve({ filter: /^node:(fs|crypto)$/ }, (args) =>
            /[/\\]sql-asm\.js$/.test(args.importer) ? { path: args.path, namespace: 'no-node' } : undefined,
          );
          b.onLoad({ filter: /.*/, namespace: 'no-node' }, () => ({
            contents: 'throw new Error("No Node API in plugin runtime");',
            loader: 'js',
          }));
        },
      },
    ],
  });
  if (Object.keys(metafile.inputs).some((path) => /\/(react-dom|@remote-dom)\//.test(path)))
    throw new Error('Unexpected DOM dependency');

  await auditSources(source, Object.keys(metafile.inputs), diagnostics, guarded, classes.pending ? classes : undefined);
  classes.finish();
  const checkedLengths = [...guarded.keys()].sort().flatMap((file) => [...guarded.get(file).sites.values()]);
  const checkedTransforms = [...guarded.keys()].sort().flatMap(file => [...guarded.get(file).transforms.values()]);
  const checkedData = [...guarded.keys()].sort().flatMap(file =>
    [...guarded.get(file).data.values()].map(({ file, line, column, key }) => ({ file, line, column, key })));
  const staticChecks = [...guarded.keys()].sort().flatMap(file => guarded.get(file).staticChecks);
  const { diagnostics: blocking, hints } = partitionDiagnostics(diagnostics);
  await writeFile(
    dest + '.diagnostics.json',
    JSON.stringify({ mode, diagnostics: blocking, hints, checkedLengths, checkedTransforms, checkedData, staticChecks }, null, 2),
  );
  if (mode === '--release' && blocking.length > 0)
    throw new Error(formatReleaseFailure(blocking, dest + '.diagnostics.json'));
  for (const name of ['LICENSE', 'NOTICE', 'README.md', 'assets', 'licenses']) {
    try {
      await cp(join(source, name), join(pkg, name), { recursive: true });
    } catch (e) {
      if (e.code !== 'ENOENT') throw e;
    }
  }
  manifest.engines.api = '>=0.2.0 <0.3.0';
  manifest.main.browser = 'browser.js';
  manifest.features ??= {};
  for (const feature of ['views.viewport', 'views.visibility']) {
    if (!manifest.features.required?.includes(feature)) {
      manifest.features.optional = [...new Set([...(manifest.features.optional ?? []), feature])];
    }
  }
  await writeFile(join(pkg, 'netcatty.plugin.json'), JSON.stringify(manifest, null, 2));
  await packPlugin(pkg, dest);
  if (mode === '--preview') {
    console.warn(
      'Preview only.',
      blocking.length,
      'blocking,',
      hints.length,
      'hints in',
      dest + '.diagnostics.json',
    );
  }
} finally {
  await rm(pkg, { recursive: true, force: true });
}
