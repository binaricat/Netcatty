// Run from the GPUI repository: node scripts/test-lab/completion-specs.mjs ../Netcatty
// Requires the Electron checkout's installed dependencies. No commands are executed.
import { spawnSync } from 'node:child_process';
import { closeSync, mkdtempSync, openSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const root = resolve(process.argv[2] ?? '../Netcatty');
const require = createRequire(join(root, 'package.json'));
const { tsImport } = require('tsx/esm/api');
const handlers = {};
require('./electron/main/registerBridges.cjs').registerFigSpecHandlers({
  handle(key, callback) { handlers[key] = callback; },
}, join(root, 'electron'));
const bridge = {
  listFigSpecs: os => handlers['netcatty:figspec:list'](null, os),
  loadFigSpec: (name, os) => handlers['netcatty:figspec:load'](null, name, os),
};
globalThis.window = { netcatty: bridge };
Object.defineProperty(globalThis, 'localStorage', {
  value: { getItem: () => null, setItem() {}, removeItem() {} },
});
const engine = join(root, 'components/terminal/autocomplete/completionEngine.ts');
const { getCompletions } = await tsImport(pathToFileURL(engine).href, import.meta.url);

const array = value => value == null ? [] : Array.isArray(value) ? value : [value];
function inputsFor(name, spec) {
  const seen = new Set();
  const inputs = new Set();
  function visit(node, path) {
    if (!node || seen.has(node)) return;
    seen.add(node);
    inputs.add(path);
    inputs.add(path + ' ');
    inputs.add(path + ' --');
    for (const option of array(node.options)) {
      const key = array(option.name)[0];
      if (key && array(option.args).some(arg => arg?.suggestions?.length)) {
        inputs.add(path + ' ' + key + ' ');
      }
    }
    for (const child of array(node.subcommands)) {
      const sub = array(child.name)[0];
      if (typeof sub === 'string' && sub) visit(child, path + ' ' + sub);
    }
  }
  visit(spec, name);
  return inputs;
}

async function collect(os, fd) {
  let count = 0;
  let skipped = 0;
  const names = await bridge.listFigSpecs(os);
  for (const name of names) {
    if (name.includes('/')) continue;
    const spec = await bridge.loadFigSpec(name, os);
    if (!spec) continue;
    for (const input of inputsFor(name, spec)) {
      let rows;
      try {
        rows = await getCompletions(input, { os, maxResults: 50, skipPathCompletion: true });
      } catch (error) {
        // These bundled specs contain null/undefined aliases. Only ignore
        // the known reference failure, never a new exception or a Rust mismatch.
        if (!['next', 'remotion'].includes(name) || !(error instanceof TypeError)
            || !/Cannot read properties of (null|undefined) \(reading 'startsWith'\)/.test(error.message)) throw error;
        console.warn('SKIP Electron', os, JSON.stringify(input), error.message);
        skipped++;
        continue;
      }
      writeFileSync(fd, JSON.stringify([os, input, rows.map(s => s.text)]) + '\n');
      count++;
    }
  }
  if (!count || skipped > 24) throw new Error(`${os}: invalid sample counts (${count}, ${skipped} skipped)`);
  console.log(`RESULT ${os}: ${count} inputs, ${skipped} Electron errors`);
}

const dir = mkdtempSync(join(tmpdir(), 'netcatty-completion-'));
try {
  const path = join(dir, 'examples.jsonl');
  const fd = openSync(path, 'wx');
  try {
    for (const os of ['linux', 'macos']) await collect(os, fd);
  } finally {
    closeSync(fd);
  }
  const result = spawnSync('cargo', [
    'test', '--offline', '--locked', '-p', 'netcatty-terminal', '--lib', '--features', 'ui-tests',
    'compare_electron_fig_catalogs', '--', '--ignored', '--nocapture',
  ], { env: { ...process.env, NETCATTY_FIG_EXAMPLES: path }, stdio: 'inherit' });
  if (result.error) throw result.error;
  process.exitCode = result.status ?? 1;
} finally {
  rmSync(dir, { recursive: true, force: true });
}
