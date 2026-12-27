// Collect verified frame pairs into one review index. Pixel differences are
// diagnostic. Completeness, matching packages and provenance are mandatory.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, relative, resolve } from 'node:path';
import frames from './frames.cjs';

const [output, ...args] = process.argv.slice(2);
const scenarios = ['forms', 'tools', 'context', 'chart', 'fleet'];
assert(output && args.length === scenarios.length * 2,
  'usage: node review.mjs OUTPUT.json (ELECTRON GPUI) for forms, tools, context, chart and fleet in order');
const read = file => JSON.parse(readFileSync(file, 'utf8'));
const digest = file => createHash('sha256').update(readFileSync(file)).digest('hex');
const packages = {};
const pairs = [];
const evidence = [];
const link = path => relative(dirname(resolve(output)), path);
for (const scenario of scenarios) {
  const reference = resolve(args.shift());
  const actual = resolve(args.shift());
  const { plugins, count } = frames.plan({ [scenario]: true });
  for (const locale of ['en', 'zh-CN']) {
    const manifestPath = join(actual, locale, 'gpui.json');
    const manifest = read(manifestPath);
    const diff = join(actual, 'diff-' + locale);
    const comparisonPath = join(diff, 'comparison.json');
    const comparisons = read(comparisonPath);
    frames.plan(manifest);
    evidence.push({ scenario, locale, manifest: link(manifestPath), comparison: link(comparisonPath),
      hashes: { manifest: digest(manifestPath), comparison: digest(comparisonPath) } });
    assert.equal(manifest[scenario], true, scenario);
    assert.equal(manifest.timerScale, 1, 'Accelerated or slowed timers');
    assert.equal(manifest.records.length, count, scenario);
    assert.equal(comparisons.length, count, scenario);
    const records = new Map(manifest.records.map(record => [record.name, record]));
    const scores = new Map(comparisons.map(record => [record.name, record]));
    for (const [plugin, stages] of Object.entries(plugins)) {
      for (const [stage, fixture] of stages) {
        for (const theme of ['light', 'dark']) {
          for (const width of [760, 1100]) {
            const suffix = locale === 'en' ? '' : '-' + locale;
            const name = [plugin, stage, width, theme].join('-') + suffix + '.png';
            const record = records.get(name);
            const score = scores.get(name);
            assert(record && score, 'Missing ' + name);
            assert.equal(record.locale, locale);
            assert.equal(record.plugin, plugin);
            assert.equal(record.width, width);
            assert.equal(record.height, 760);
            assert.equal(record.scale, 2);
            assert.equal(record.epoch, 1797681600000, 'Unexpected clock at ' + name);
            assert.equal(record.font, '.SystemUIFont');
            assert.ok(record.fontAdvance > 0, 'Missing font measure at ' + name);
            assert.equal(record.theme, theme === 'light' ? 'snow' : 'midnight');
            assert.match(record.package, /^[0-9a-f]{64}$/);
            packages[plugin] ??= record.package;
            assert.equal(record.package, packages[plugin], 'Package changed at ' + name);
            const ref = 'electron-' + plugin + '/' + [theme, width, fixture].join('-') + '.png';
            assert.equal(record.reference, ref);
            const electron = join(reference, locale, ref);
            const gpui = join(actual, locale, name);
            const difference = join(diff, name);
            assert.equal(digest(electron), score.reference, electron);
            assert.equal(digest(gpui), score.actual, gpui);
            assert.equal(record.image, score.actual, name);
            pairs.push({ scenario, plugin, stage, locale, theme, width,
              electron: link(electron), gpui: link(gpui), difference: link(difference),
              hashes: { electron: score.reference, gpui: score.actual, difference: digest(difference) } });
          }
        }
      }
    }
  }
  console.log(scenario, 2 * count, 'pairs');
}
writeFileSync(output, JSON.stringify({ packages, evidence, pairs }, null, 2) + '\n', { flag: 'wx' });
console.log('Indexed', pairs.length, 'pairs. Inspect visuals and behavior separately.');
