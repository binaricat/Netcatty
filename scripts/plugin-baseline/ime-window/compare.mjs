// Compare committed text with the stock Electron renderer, independently
// of the native runner's own assertions. Inputs are isolated test outputs.
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';

const [original, monitor, database] = process.argv.slice(2);
assert(original && monitor && database, 'Expected Electron, Monitor and Database evidence folders');
for (const [plugin, dir] of [['monitor', monitor], ['database', database]]) {
  const refs = readdirSync(original).filter(n => n.startsWith(plugin + '-ime.'));
  assert.equal(refs.length, 1);
  const rows = JSON.parse(readFileSync(join(original, refs[0], 'en/system-input.json')));
  const ref = Object.fromEntries(rows.map(row => [row.stage, row]));
  const actual = readFileSync(join(dir, 'run.log'), 'utf8');
  assert(actual.includes('plugin=com.binaricat.netcatty-' + plugin + ' version='));
  const commits = [...actual.matchAll(/^commits=(.+)$/gm)].map(m => JSON.parse(m[1]));
  const fields = plugin === 'database' ? 2 : 1;
  assert.equal(commits.length, fields);
  const expected = ['seed', 'space', 'after Return', 'after blur'].map(stage => ref[stage].values[0]);
  assert.deepEqual(expected, ['🌱', '🌱中文', '🌱中文zhong', '🌱中文zhonglin']);
  assert.deepEqual(commits[0], expected);
  assert.deepEqual(ref['after blur'].focused, [false, true]);
  assert.deepEqual(ref.returned.focused, [true, false]);
  assert.deepEqual(ref.cancelled.values, ref['after blur'].values);
  if (fields === 2) {
    assert.deepEqual(commits[1], expected.map(v => v.replace('🌱', '🚀')));
    const travel = ref['before Return'].targets[0].y - ref.scrolled.targets[0].y;
    assert.ok(travel > 10 && Math.abs(travel - Number(actual.match(/scroll: caret delta=([\d.]+)/)?.[1])) <= 1);
    assert.deepEqual(ref.scrolled.values, ref['before Return'].values);
  }
  assert.equal([...actual.matchAll(/^candidate panel visible near cursor /gm)].length, 4 * fields + 1);
  assert.equal([...actual.matchAll(/^candidate at blur retained=/gm)].length, fields);
  assert.equal([...actual.matchAll(/^ready candidate dismissed$/gm)].length, 3 * fields + 1);
  assert(actual.includes('PASS: system Pinyin candidates closed with window'));
  assert(actual.includes('PASS: closed while composing, released ' + (fields === 2 ? 8 : 2) + ' input(s)'));
  console.log(plugin, 'matched selection, Return, blur, refocus and native cleanup');
}
