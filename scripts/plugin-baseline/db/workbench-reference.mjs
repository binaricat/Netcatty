// Reuse the original plugin regression, the deterministic replay and the real
// Electron renderer. Only adapt disposable test harnesses, never the plugin.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdir, mkdtemp, readFile, rm, symlink, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { createHash } from 'node:crypto';

const here = import.meta.dirname;
const root = resolve(here, '../../..');
const source = resolve(process.argv[2] || join(root, 'target/v1-design/database'));
const host = resolve(process.env.NETCATTY_HOST_ROOT || join(root, '../netcatty'));
const renderer = join(host, 'scripts/plugin-react-baseline');
const parent = resolve(process.env.NETCATTY_BASELINE_OUT || join(root, 'target/plugin-baseline'));
const sha = bytes => createHash('sha256').update(bytes).digest('hex');

export function change(code, before, after) {
  assert.equal(code.split(before).length, 2, 'Baseline harness changed: ' + before);
  return code.replace(before, () => after);
}

function run(exe, args, locale) {
  const result = spawnSync(exe, args, {
    stdio: 'inherit', timeout: 240000, cwd: root,
    env: { ...process.env, TZ: 'UTC', NETCATTY_HOST_ROOT: host, NETCATTY_BASELINE_LOCALE: locale },
  });
  if (result.error) throw result.error;
  assert.equal(result.status, 0, args[0]);
}

export async function workbenchReference({
  name, cases, clicks, scope, route, adaptRenderer, bottom = [], verify = () => {}, stageLocale = locale => locale,
}) {
  await mkdir(parent, { recursive: true });
  const out = await mkdtemp(join(parent, name + '-reference.'));
  console.log(name, 'references:', out);
  const temp = await mkdtemp(join(out, '.harness-'));
  try {
    const upstream = await readFile(join(source, 'scripts/ui-regression.mjs'), 'utf8');
    const end = upstream.lastIndexOf('  assert.deepEqual(errors, []);');
    assert.ok(end > 0);
    // Preserve the end marker used by the stock Chinese replay helper.
    const script = route(upstream) + '\n  // Switch engines (SQLite\n' + upstream.slice(end);
    let replay = await readFile(join(here, '../database-replay.mjs'), 'utf8');
    replay = change(replay, "await readFile(join(source, 'scripts/ui-regression.mjs'), 'utf8')", JSON.stringify(script));
    replay = change(replay, "locale === 'en' ? 9 : 2", String(cases.length));
    replay = change(replay, '{ ...report, theme,', '{ ...report, scope: ' + JSON.stringify(scope) + ', theme,');
    await writeFile(join(temp, 'replay.mjs'), replay);
    await symlink(join(host, 'node_modules'), join(temp, 'node_modules'), 'dir');
    const build = change(await readFile(join(renderer, 'build.mjs'), 'utf8'),
      "resolve(import.meta.dirname, '../..')", 'process.env.NETCATTY_HOST_ROOT');
    const surface = await readFile(join(renderer, 'surface.jsx'), 'utf8');
    const capture = change(await readFile(join(renderer, 'capture.cjs'), 'utf8'),
      "language === 'en' ? files : paired", 'files');
    const adapted = adaptRenderer(surface, capture);
    await writeFile(join(temp, 'surface.jsx'), adapted.surface.replaceAll("'../../", "'" + host + '/'));
    await writeFile(join(temp, 'build.mjs'), build);
    await writeFile(join(temp, 'capture.cjs'), adapted.capture);
    for (const locale of ['en', 'zh-CN']) {
      const folder = join(out, locale);
      const fixtures = join(folder, 'database'), images = join(folder, 'electron-database');
      run(process.execPath, [join(temp, 'replay.mjs'), source, fixtures], locale);
      run(process.env.NETCATTY_VITE_NODE || process.execPath, [join(temp, 'build.mjs'), source, fixtures, images], locale);
      const { records } = JSON.parse(await readFile(join(images, 'electron.json')));
      assert.equal(records.length, (cases.length + bottom.length) * 4);
      for (const theme of ['light', 'dark']) {
        const actions = JSON.parse(await readFile(join(fixtures, theme + '-actions.json')));
        assert.deepEqual(actions.filter(a => a.snapshot).map(a => a.snapshot), cases);
        assert.equal(actions.filter(a => a.event?.type === 'click').length, clicks);
        await verify({ actions, fixtures, locale, theme });
        for (const stage of [...cases, ...bottom]) {
          const fixture = sha(await readFile(join(fixtures, theme, stage.replace(/-bottom$/, '') + '.json')));
          for (const width of [1100, 760]) {
            const name = [theme, width, stage].join('-') + '.png';
            const frame = records.find(r => r.name === name);
            assert.equal(frame.locale, stageLocale(locale, stage));
            assert.equal(frame.fixture, fixture);
            assert.equal(frame.image, sha(await readFile(join(images, name))));
            assert.equal(frame.height, 760);
            assert.equal(frame.width, width);
            assert.equal(frame.scale, 2);
          }
        }
      }
      console.log(locale, records.length, 'frames validated');
    }
  } finally {
    await rm(temp, { recursive: true, force: true });
  }
}
