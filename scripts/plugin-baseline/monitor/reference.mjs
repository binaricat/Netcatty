// node scripts/plugin-baseline/monitor/reference.mjs
// Replay synthetic hosts only. Pass the printed <out>/<locale> to compare.cjs.
// This expands the Chinese checkpoints in a private copy of the capture driver.
// The V1 plugin, Electron view and standard two-plugin baseline are untouched.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdir, mkdtemp, readFile, rm, symlink, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';

const here = import.meta.dirname;
const root = resolve(here, '../../..');
const host = resolve(process.env.NETCATTY_HOST_ROOT || join(root, '../netcatty'));
const renderer = join(host, 'scripts/plugin-react-baseline');
const revision = 'd2fa46fc8c50318e1898b60d85cb168e7276d01b';
const stages = [
  '01-welcome',
  '02-new-panel',
  '03-cards',
  '04-table',
  '05-compare',
  '06-wallboard',
  '07-detail',
  '08-widgets',
  '09-processes',
  '10-services',
  '11-network',
  '12-health',
  '13-alerts',
  '14-paused',
  '15-resumed',
];
const parent = resolve(process.env.NETCATTY_BASELINE_OUT || join(root, 'target/plugin-baseline'));
await mkdir(parent, { recursive: true });
const out = await mkdtemp(join(parent, 'monitor-reference.'));
console.log('Monitor references:', out);
const temp = await mkdtemp(join(out, '.harness-'));
const source = join(out, 'source-monitor');
const sha = (raw) => createHash('sha256').update(raw).digest('hex');

function run(command, args, locale, cwd = root) {
  execFileSync(command, args, {
    cwd,
    timeout: 300000,
    stdio: 'inherit',
    env: { ...process.env, TZ: 'UTC', NETCATTY_HOST_ROOT: host, NETCATTY_BASELINE_LOCALE: locale },
  });
}

function change(code, before, after) {
  assert.equal(code.split(before).length, 2, 'Baseline harness changed: ' + before);
  return code.replace(before, () => after);
}

async function validate(locale, fixtures, images) {
  const { records } = JSON.parse(await readFile(join(images, 'electron.json')));
  assert.equal(records.length, stages.length * 4);
  const unique = new Set();
  for (const theme of ['light', 'dark']) {
    const log = JSON.parse(await readFile(join(fixtures, theme + '-run.json')));
    assert.equal(log.locale, locale);
    assert.equal(log.theme, theme);
    assert.equal(log.epoch, 1797681600000);
    assert.equal(log.rounds, 100);
    assert.deepEqual(log.afterClose, { timers: 0, observers: 0, receivers: 0, environment: 0 });
    assert.deepEqual(
      log.steps.filter((s) => s.action === 'snapshot').map((s) => s.detail),
      stages,
    );
    for (const stage of stages) {
      const fixture = sha(await readFile(join(fixtures, theme, stage + '.json')));
      for (const width of [760, 1100]) {
        const name = [theme, width, stage].join('-') + '.png';
        const frame = records.find((r) => r.name === name);
        assert.ok(frame, name);
        assert.equal(frame.locale, locale);
        assert.equal(frame.theme, theme === 'light' ? 'snow' : 'midnight');
        assert.equal(frame.font, 'system-ui, sans-serif');
        assert.ok(frame.fontAdvance > 0);
        assert.equal(frame.width, width);
        assert.equal(frame.height, 760);
        assert.equal(frame.scale, 2);
        assert.equal(frame.fixture, fixture);
        const png = await readFile(join(images, name));
        assert.equal(png.readUInt32BE(16), width * 2);
        assert.equal(png.readUInt32BE(20), 1520);
        assert.equal(frame.image, sha(png));
        unique.add(frame.image);
      }
    }
  }
  assert.equal(unique.size, records.length, 'Duplicate or stale frames');
  console.log(locale, records.length, 'frames validated');
}

try {
  await mkdir(source);
  const archive = join(temp, 'source.tar');
  run('git', ['-C', join(root, '../netcatty-monitor-plugin'), 'archive', '--output=' + archive, revision]);
  run('tar', ['-xf', archive, '-C', source]);
  await writeFile(join(out, 'monitor.revision'), revision + '\n');
  await writeFile(join(out, 'host.txt'), execFileSync('git', ['-C', host, 'rev-parse', 'HEAD']));
  const inputs = execFileSync('find', ['src', 'assets', '-type', 'f'], { cwd: source, encoding: 'utf8' })
    .trim()
    .split('\n')
    .sort();
  const digest = () => execFileSync('shasum', ['-a', '256', ...inputs], { cwd: source, encoding: 'utf8' });
  const before = digest();
  await writeFile(join(out, 'monitor.sha256'), before);
  run('npm', ['ci', '--prefer-offline', '--ignore-scripts', '--no-audit', '--no-fund'], undefined, source);

  await symlink(join(host, 'node_modules'), join(temp, 'node_modules'), 'dir');
  const build = change(
    await readFile(join(renderer, 'build.mjs'), 'utf8'),
    "resolve(import.meta.dirname, '../..')",
    'process.env.NETCATTY_HOST_ROOT',
  );
  await writeFile(
    join(temp, 'build.mjs'),
    change(build, "join(import.meta.dirname, 'surface.jsx')", JSON.stringify(join(renderer, 'surface.jsx'))),
  );
  const capture = change(
    await readFile(join(renderer, 'capture.cjs'), 'utf8'),
    "language === 'en' ? files : paired",
    'files',
  );
  await writeFile(join(temp, 'capture.cjs'), capture);
  for (const locale of ['en', 'zh-CN']) {
    const folder = join(out, locale);
    const fixtures = join(folder, 'monitor');
    const images = join(folder, 'electron-monitor');
    await mkdir(folder);
    await writeFile(join(folder, 'locale.txt'), locale + '\n');
    for (const theme of ['light', 'dark']) {
      run(
        process.execPath,
        [
          '--expose-gc',
          join(here, 'replay.mjs'),
          '--source',
          source,
          '--locale',
          locale,
          '--theme',
          theme,
          '--out',
          join(fixtures, theme),
          '--rounds',
          '100',
        ],
        locale,
      );
    }
    run(
      process.env.NETCATTY_VITE_NODE || process.execPath,
      [join(temp, 'build.mjs'), source, fixtures, images],
      locale,
    );
    await validate(locale, fixtures, images);
  }
  assert.equal(digest(), before, 'Monitor source changed during capture');
} finally {
  await rm(temp, { recursive: true, force: true });
  await rm(join(source, 'node_modules'), { recursive: true, force: true });
}
