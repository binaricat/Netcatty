// Drive the real isolated Electron renderer with unmodified connection-reference
// fixtures. Only the temporary capture harness exposes its closed shadow root.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdir, mkdtemp, readFile, rm, symlink, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { change } from '../db/workbench-reference.mjs';

const pager = process.argv[5] === '--pager';
const [source, reference, out] = process.argv.slice(2).map(p => resolve(p));
assert(source && reference && out, 'Expected Database source, connection reference and output');
const host = resolve(process.env.NETCATTY_HOST_ROOT || join(import.meta.dirname, '../../../../netcatty'));
const renderer = join(host, 'scripts/plugin-react-baseline');
await mkdir(out, {recursive:true});
const temp = await mkdtemp(join(out, '.harness-'));
try {
  await symlink(join(host, 'node_modules'), join(temp, 'node_modules'), 'dir');
  const build = change(await readFile(join(renderer, 'build.mjs'), 'utf8'),
    "resolve(import.meta.dirname, '../..')", 'process.env.NETCATTY_HOST_ROOT');
  let surface = await readFile(join(renderer, 'surface.jsx'), 'utf8');
  surface = change(surface, 'onEvent={() => {}}', 'onEvent={event => window.iconEvents.push(event)}');
  surface = change(surface, 'let content;', 'let content; window.iconEvents = [];');
  surface = change(surface, 'const surface = document.querySelector',
    'window.fixtureContent = content; const surface = document.querySelector');
  if (pager) {
    surface = change(surface, 'locale, expectedText', 'locale, expectedText, keep');
    surface = change(surface, 'flushSync(() => root.render(null));', 'if (!keep) flushSync(() => root.render(null));');
    surface = change(surface, 'let content;', 'let content = keep ? window.fixtureContent : undefined;');
  }
  const capture = await readFile(join(renderer, 'capture.cjs'), 'utf8');
  const start = capture.indexOf('  const records = [];');
  const end = capture.indexOf('  window.destroy();', start);
  assert(start > 0 && end > start);
  const run = '  await require(' + JSON.stringify(join(import.meta.dirname, pager ? 'pager-probe.cjs' : 'icons-probe.cjs')) +
    ')({window, wc, css, images, fixtures, output, language});\n';
  await writeFile(join(temp, 'surface.jsx'), surface.replaceAll("'../../", "'" + host + '/'));
  await writeFile(join(temp, 'build.mjs'), build);
  await writeFile(join(temp, 'capture.cjs'), capture.slice(0, start) + run + capture.slice(end));
  for (const locale of ['en','zh-CN']) {
    const child = spawnSync(process.env.NETCATTY_VITE_NODE || process.execPath,
      [join(temp, 'build.mjs'), source, join(reference, locale, 'database'), join(out, locale)], {
        stdio: 'inherit', timeout: 180000,
        env: {...process.env, TZ:'UTC', NETCATTY_HOST_ROOT:host, NETCATTY_BASELINE_LOCALE:locale},
      });
    if (child.error) throw child.error;
    assert.equal(child.status, 0, locale);
  }
} finally {
  await rm(temp, {recursive:true, force:true});
}
