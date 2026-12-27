// Each argument is an untouched fixture directory. The full two-locale
// replay shares source-monitor between its language subdirectories.
// Only the temporary test harness is instrumented.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdir, mkdtemp, readFile, rm, symlink, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';

const here = import.meta.dirname;
const root = resolve(here, '../../..');
const host = resolve(process.env.NETCATTY_HOST_ROOT || join(root, '../netcatty'));
const runner = join(host, 'scripts/plugin-react-baseline');
export async function runFieldProbe(
  probe,
  {
    parent = join(root, 'target/plugin-baseline'),
    sourceRoot = (ref) => ref,
    plugin = 'monitor',
    inputs = process.argv.slice(2),
  } = {},
) {
  assert(['maxlength', 'resize', 'search', 'grid', 'checkbox', 'ime', 'alert-focus', 'alert-rules', 'wall-keys', 'widget-resize'].includes(probe));
  assert(plugin === 'monitor' || (plugin === 'database' && ['checkbox', 'ime'].includes(probe)));
  const refs = inputs.map((name) => resolve(name));
  assert(refs.length, 'Supply at least one plugin reference directory');
  await mkdir(parent, { recursive: true });
  const out = await mkdtemp(join(parent, probe === 'maxlength' ? 'monitor-length.' : `${plugin}-${probe}.`));
  console.log('Output', out);
  const temp = await mkdtemp(join(out, '.harness-'));
  function change(text, from, to) {
    assert.equal(text.split(from).length, 2, 'Baseline changed: ' + from);
    return text.replace(from, () => to);
  }
  try {
    await symlink(join(host, 'node_modules'), join(temp, 'node_modules'), 'dir');
    const build = change(
      await readFile(join(runner, 'build.mjs'), 'utf8'),
      "resolve(import.meta.dirname, '../..')",
      'process.env.NETCATTY_HOST_ROOT',
    );
    let surface = await readFile(join(runner, 'surface.jsx'), 'utf8');
    surface = change(surface, 'onEvent={() => {}}', 'onEvent={event => window.reportField?.(event)}');
    surface = change(
      surface,
      'const surface = document.querySelector',
      'window.fixtureContent = content; const surface = document.querySelector',
    );
    surface = change(
      surface,
      'window.fixtureContent = content;',
      `window.fixtureContent = content;
     window.patchTree = (next) => flushSync(() =>
       root.render(<PluginRemoteSurface tree={next} css={css} loadImage={loadImage} onEvent={event => window.reportField?.(event)} />));`,
    );
    if (probe === 'checkbox' || probe === 'widget-resize') {
      // Widgets mounts in a second, portaled surface. Retain both closed
      // roots only during this isolated frame and preserve their mode.
      surface = change(surface, 'let content;', 'let content; window.checkRoots = [];');
      surface = change(surface, 'const shadow = attach.call(this, options);',
        'const shadow = attach.call(this, options); window.checkRoots.push(shadow);');
      surface = change(surface, 'Element.prototype.attachShadow = attach;',
        'window.finishCapture = () => { Element.prototype.attachShadow = attach; };');
    }
    let capture = await readFile(join(runner, 'capture.cjs'), 'utf8');
    const start = capture.indexOf('  const records = [];');
    const end = capture.indexOf('  window.destroy();', start);
    assert(start > 0 && end > start);
    capture =
      capture.slice(0, start) +
      '  await require(' +
      JSON.stringify(join(here, probe + '-probe.cjs')) +
      ')({window, wc, css, images, fixtures, output, language});\n' +
      capture.slice(end);
    await writeFile(join(temp, 'surface.jsx'), surface.replaceAll("'../../", "'" + host + '/'));
    await writeFile(join(temp, 'build.mjs'), build);
    await writeFile(join(temp, 'capture.cjs'), capture);
    for (const ref of refs) {
      const revision = (await readFile(join(sourceRoot(ref), plugin + '.revision'), 'utf8')).trim();
      assert.equal(revision, plugin === 'monitor'
        ? 'd2fa46fc8c50318e1898b60d85cb168e7276d01b'
        : 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad');
      const locale = (await readFile(join(ref, 'locale.txt'), 'utf8')).trim();
      assert(['en', 'zh-CN'].includes(locale));
      const args = [
        join(temp, 'build.mjs'),
        join(sourceRoot(ref), 'source-' + plugin),
        join(ref, plugin),
        join(out, locale),
      ];
      const child = spawnSync(process.env.NETCATTY_VITE_NODE || process.execPath, args, {
        stdio: 'inherit',
        timeout: 180000,
        env: { ...process.env, TZ: 'UTC', NETCATTY_HOST_ROOT: host, NETCATTY_BASELINE_LOCALE: locale },
      });
      if (child.error) throw child.error;
      assert.equal(child.status, 0, 'Electron field probe failed');
    }
    return out;
  } finally {
    await rm(temp, { recursive: true, force: true });
  }
}
