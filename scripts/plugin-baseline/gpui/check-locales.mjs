// Check that every English frame has a different Chinese counterpart from the same build.
import assert from 'node:assert/strict';
import frames from './frames.cjs';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { basename, join, resolve } from 'node:path';

const root = resolve(process.argv[2]);
const { count } = frames.plan(frames.selection(process.env));
function load(locale) {
  const folder = join(root, locale);
  const { records } = JSON.parse(readFileSync(join(folder, 'gpui.json')));
  assert.equal(records.length, count, locale);
  const byReference = new Map();
  for (const frame of records) {
    assert.equal(frame.locale, locale);
    assert.equal(basename(frame.name), frame.name);
    const png = readFileSync(join(folder, frame.name));
    assert.equal(createHash('sha256').update(png).digest('hex'), frame.image, frame.name);
    assert.ok(!byReference.has(frame.reference), frame.name);
    byReference.set(frame.reference, frame);
  }
  return byReference;
}
const en = load('en');
const zh = load('zh-CN');
for (const [key, frame] of en) {
  const translated = zh.get(key);
  assert.ok(translated, key);
  for (const field of ['plugin', 'package', 'theme', 'width', 'height', 'scale', 'font', 'fontAdvance', 'epoch']) {
    assert.equal(frame[field], translated[field], key + ' ' + field);
  }
  assert.notEqual(frame.image, translated.image, key + ' unchanged across languages');
}
console.log('Verified', count, 'English and Chinese frame pairs using identical plugin packages');
