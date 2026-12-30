// Run the upstream test unchanged on disk. Instrument its private harness copy for replay evidence.
import { readFile, writeFile, mkdir, rm } from 'node:fs/promises';
import { spawnSync } from 'node:child_process';
import { resolve, join } from 'node:path';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';

const root = resolve(import.meta.dirname, '../..');
const source = resolve(process.argv[2] || join(root, 'target/v1-design/database'));
const out = resolve(process.argv[3] || join(root, 'target/plugin-baseline/database'));
const original = await readFile(join(source, 'scripts/ui-regression.mjs'), 'utf8');
assert.equal(JSON.parse(await readFile(join(source, 'package.json'))).version, '0.3.6');
const locale = process.env.NETCATTY_BASELINE_LOCALE ?? 'en';
assert.ok(['en', 'zh-CN'].includes(locale));
const expectedCount = locale === 'en' ? 9 : 2;

// The original English regression continues into graph and SQLite workflows,
// then changes locale itself. For the paired Chinese captures, cold-start the
// same workbench in Chinese and finish after the second checkpoint. Only this
// disposable test harness is instrumented. Plugin sources remain untouched.
function pairedChineseHarness(code) {
  const afterPicker = code.indexOf('  // Switch engines (SQLite');
  const checks = code.lastIndexOf('  assert.deepEqual(errors, []);');
  assert.ok(afterPicker > 0 && checks > afterPicker, 'Database harness checkpoints changed');
  let harness = code.slice(0, afterPicker) + code.slice(checks);
  for (const [english, chinese] of [
    ['Launch Sample SQLite', '启动示例 SQLite'],
    ['New Connection', '新建连接'],
    ['Open Local SQLite File', '打开本地 SQLite 文件'],
    ['Open Synthetic Graph', '打开示例图谱（模拟）'],
  ]) {
    assert.ok(harness.includes("'" + english + "'"));
    harness = harness.replaceAll("'" + english + "'", "'" + chinese + "'");
  }
  return harness.replace("locale: 'en',", "locale: 'zh-CN',")
    .replace("await snapshot('02-connection-picker');",
      "assert.ok(text(tree).includes('选择数据库引擎')); await snapshot('02-connection-picker');")
    .replace(/scope: 'Real [^']*'/, "scope: 'Chinese welcome and connection picker only'");
}
const harness = locale === 'en' ? original : pairedChineseHarness(original);
const clock = '2026-12-19T12:00:00Z';
const banner = `
const RealDate = globalThis.Date;
class Date extends RealDate {
  constructor(...args) { super(...(args.length ? args : [Date.now()])); }
  static now() { return RealDate.parse('${clock}'); }
}
let seed = 8381;
const Math = Object.create(globalThis.Math, {random: {value: () => ((seed = globalThis.Math.imul(seed,1664525)+1013904223 >>> 0)/4294967296)}});
const performance = {now: () => globalThis.fixtureTime};
`;
for (const theme of ['light', 'dark']) {
  const evidence = join(out, theme);
  await mkdir(evidence, { recursive: true });
  const runner = join(evidence, 'replay.mjs');
  const script = harness
    .replace(
      'globalThis.IS_REACT_ACT_ENVIRONMENT = true;',
      `
    globalThis.IS_REACT_ACT_ENVIRONMENT = true;
    globalThis.fixtureTime = 0;
    let serial = 0;
    const timers = new Map();
    window.setTimeout = (fn,ms=0,...args) => {
      timers.set(++serial, {fn,args,at: globalThis.fixtureTime + Math.max(1,ms)});
      return serial;
    };
    window.clearTimeout = id => timers.delete(id);
    async function advance(ms) {
      const end = globalThis.fixtureTime + ms;
      for (;;) {
        const next = [...timers.entries()].sort((a,b) => a[1].at - b[1].at)[0];
        if (!next || next[1].at > end) break;
        const [id, timer] = next;
        timers.delete(id);
        globalThis.fixtureTime = timer.at;
        timer.fn(...timer.args);
        await Promise.resolve();
      }
      globalThis.fixtureTime = end;
      await new Promise(resolve => setImmediate(resolve));
    }`,
    )
    .replace('new Promise((resolve) => setTimeout(resolve, 35))', 'advance(35)')
    .replace('await new Promise((resolve) => setTimeout(resolve, ms));', 'await advance(ms);')
    .replace("theme: 'dark',", "theme: '" + theme + "',")
    .replace('outfile: bundle,', 'outfile: bundle, banner: {js:' + JSON.stringify(banner) + '},')
    .replace(
      'const receive = (message) => {',
      'const trace = []; const receive = (message) => { trace.push(structuredClone(message));',
    )
    .replace(
      'snapshotNames.add(name);',
      'trace.push({snapshot:name,locale:context.environment.locale}); snapshotNames.add(name);',
    )
    .replace(
      'dom.window.close();',
      "dom.window.close(); await writeFile(path.join(evidence,'../'+context.environment.theme+'-actions.json'),JSON.stringify(trace,null,2));",
    );
  await writeFile(runner, script);
  const result = spawnSync(process.execPath, [runner], {
    cwd: source,
    encoding: 'utf8',
    timeout: 90000,
    env: {
      ...process.env,
      TZ: 'UTC',
      NETCATTY_HOST_ROOT: process.env.NETCATTY_HOST_ROOT || resolve(root, '../netcatty'),
      NETCATTY_REACT_EVIDENCE: evidence,
    },
  });
  if (result.status !== 0) throw new Error(result.stderr || String(result.error));
  const report = JSON.parse(result.stdout);
  assert.equal(report.status, 'PASS');
  assert.equal(report.snapshots, expectedCount);
  const trace = JSON.parse(await readFile(join(out, theme + '-actions.json')));
  const frames = trace.filter((step) => step.snapshot);
  assert.equal(frames.length, expectedCount);
  assert.deepEqual(frames.slice(0, 2).map((frame) => frame.locale), [locale, locale]);
  assert.equal(trace.at(-1).kind, 'host-ui.close');
  await writeFile(
    join(out, theme + '-report.json'),
    JSON.stringify(
      { ...report, theme, clock, runnerSha256: createHash('sha256').update(script).digest('hex') },
      null,
      2,
    ),
  );
  console.log(theme, report.snapshots, 'snapshots,', trace.length, 'steps');
  await rm(join(evidence, 'plugin.cjs'));
  await rm(runner);
}
