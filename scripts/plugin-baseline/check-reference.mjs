// Require each replay checkpoint at both widths in both themes. No partial runs.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const root = resolve(process.argv[2]);
const read = (...parts) => readFileSync(join(root, ...parts));
const json = (...parts) => JSON.parse(read(...parts));
const hash = (raw) => createHash('sha256').update(raw).digest('hex');
const language = existsSync(join(root, 'locale.txt')) ? read('locale.txt').toString().trim() : 'en';
assert.ok(['en', 'zh-CN'].includes(language));
const paired = language === 'zh-CN';
for (const [name, count] of [
  ['database', paired ? 2 : 9],
  ['monitor', 15],
]) {
  const capture = 'electron-' + name;
  const { records } = json(capture, 'electron.json');
  assert.equal(records.length, 4 * (paired ? 2 : count));
  const unique = new Set();
  for (const theme of ['dark', 'light']) {
    let steps;
    if (name === 'database') {
      const log = json(name, theme + '-actions.json');
      assert.equal(log.at(-1).kind, 'host-ui.close');
      assert.equal(json(name, theme + '-report.json').status, 'PASS');
      steps = log.filter((s) => s.snapshot);
    } else {
      const log = json(name, theme + '-run.json');
      assert.equal(log.theme, theme);
      assert.equal(log.epoch, 1797681600000);
      assert(log.rounds >= 100);
      assert.deepEqual(log.afterClose, { timers: 0, observers: 0, receivers: 0, environment: 0 });
      steps = log.steps
        .filter((s) => s.action === 'snapshot')
        .map((s) => ({ snapshot: s.detail, locale: log.locale }));
    }
    assert.equal(steps.length, count);
    assert.deepEqual(steps.slice(0, 2).map((s) => [s.snapshot, s.locale]), [
      ['01-welcome', language],
      [name === 'database' ? '02-connection-picker' : '02-new-panel', language],
    ]);
    for (const { snapshot, locale } of paired ? steps.slice(0, 2) : steps) {
      const fixture = read(name, theme, snapshot + '.json');
      for (const width of [760, 1100]) {
        const file = theme + '-' + width + '-' + snapshot + '.png';
        const rec = records.find((r) => r.name === file);
        assert(rec, file);
        assert.equal(rec.width, width);
        assert.equal(rec.height, 760);
        assert.equal(rec.scale, 2);
        assert.equal(rec.locale, locale);
        assert.equal(rec.theme, theme === 'light' ? 'snow' : 'midnight');
        assert.equal(rec.fixture, hash(fixture));
        const image = read(capture, file);
        assert.equal(image.readUInt32BE(16), width * 2);
        assert.equal(image.readUInt32BE(20), 1520);
        assert.equal(hash(image), rec.image);
        unique.add(rec.image);
      }
    }
  }
  assert.equal(unique.size, records.length, 'duplicate or stale frames');
  console.log(name, records.length, 'different frames verified');
}
