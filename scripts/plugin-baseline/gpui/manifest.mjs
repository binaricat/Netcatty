// Keep the exact viewport and source package identity alongside the native frames.
import frames from './frames.cjs';
import { createHash } from 'node:crypto';
import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import { resolve, join } from 'node:path';

const root = resolve(process.argv[2]);
const read = file => readFileSync(join(root, file));
const sha256 = data => createHash('sha256').update(data).digest('hex');
const records = [];
const locale = process.env.NETCATTY_BASELINE_LOCALE ?? 'en';
assert.ok(['en', 'zh-CN'].includes(locale));
const suffix = locale === 'en' ? '' : '-zh-CN';
const scenario = frames.selection(process.env);
const { plugins, count } = frames.plan(scenario);
for (const [plugin, stages] of Object.entries(plugins)) {
  const pkg = sha256(read(plugin + '.ncpkg'));
  for (const [stage, fixture] of stages) {
    for (const theme of ['light', 'dark']) {
      for (const width of [760, 1100]) {
        const name = [plugin,stage,width,theme].join('-') + suffix + '.png';
        const fontAdvance = Number(read([plugin,width,theme].join('-') + suffix + '.advance'));
        assert.ok(Number.isFinite(fontAdvance) && fontAdvance > 0);
        const image = read(name);
        assert.equal(image.readUInt32BE(16), width * 2);
        assert.equal(image.readUInt32BE(20), 1520);
        records.push({
          name, plugin, package: pkg, image: sha256(image),
          reference: 'electron-' + plugin + '/' + [theme,width,fixture].join('-') + '.png',
          theme: theme === 'light' ? 'snow' : 'midnight', locale, font:'.SystemUIFont', fontAdvance,
          width, height:760, scale:2, epoch: Number(process.env.NETCATTY_BASELINE_EPOCH_MS),
        });
      }
    }
  }
}
// Closing a drawer must restore the original welcome view, pixel for pixel.
const unique = records.filter(r => !/^database-(restored|outside|reopened|escape)-/.test(r.name));
assert.equal(new Set(unique.map(r => r.image)).size, unique.length, 'duplicate native frames');
for (const frame of records.filter(r => r.name.startsWith('database-restored-'))) {
  const home = records.find(r => r.name === frame.name.replace('-restored-', '-home-'));
  assert.equal(frame.image, home.image, 'Welcome screen changed after closing history: ' + frame.name);
}
if (scenario.context) {
  for (const capture of records.filter(r => r.name.startsWith('database-customers-'))) {
    const stage = key => records.find(r => r.name === capture.name.replace('-customers-', '-' + key + '-')).image;
    assert.equal(stage('reopened'), capture.image, 'Reopened menu changed: ' + capture.name);
    assert.equal(stage('connected'), stage('outside'), 'Outside click did not restore page: ' + capture.name);
    assert.notEqual(stage('escape'), capture.image, 'Escape did not close menu: ' + capture.name);
  }
}
writeFileSync(join(root, 'gpui.json'), JSON.stringify({
  node: process.version, ...scenario,
  timerScale: Number(process.env.NETCATTY_BASELINE_TIMER_SCALE ?? 1),
  scrollbarGestures: process.env.NETCATTY_BASELINE_SCROLLBARS === '1',
  records,
}, null, 2)+'\n');
