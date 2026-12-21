import assert from 'node:assert/strict';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { test } from 'node:test';
import { transform } from 'esbuild';
import { guardAttributes } from './compile-attributes.mjs';
import { auditSources } from './audit.mjs';
import { gcTest, checkReleased } from './gc-test.mjs';
import { project } from './projection.mjs';

const example = [
  'const React = {createElement: (_, props) => props.style};',
  'export function photo(point, __ncCheckedTransform) {',
  '  return <div style={{transform:`translate(${point.x}px, ${point.y}px) scale(${point.zoom})`}}/>;',
  '}',
  'export function pin(point) {',
  '  return <button style={{transform:`translate(${point.x}px, ${point.y}px) translate(-50%, -50%)`}}/>;',
  '}',
].join('\n');

async function compile() {
  const guarded = guardAttributes('album.tsx', example);
  assert.deepEqual([...guarded.transforms.values()].map((s) => s.line), [3, 6]);
  const { code } = await transform(guarded.contents, { loader: 'tsx', format: 'esm' });
  const url = new URL('./checked-transform.mjs', import.meta.url).href;
  return import('data:text/javascript,' + encodeURIComponent(code.replace('source-probe/checked-transform', url)));
}

test('dynamic pan and zoom respect the same bounds as native projection and read each coordinate once', async () => {
  const { photo, pin } = await compile();
  let reads = 0;
  const style = photo({ get x() { reads++; return -22.5; }, y: 65536, zoom: 1.25 }, assert.fail);
  assert.equal(reads, 1);
  const viewport = { absolute: true };
  assert.equal(project(viewport, { ...style, 'transform-origin': '0 0' }).scale, 1.25);
  assert.equal(viewport.left, -22.5);
  assert.equal(viewport.top, 65536);
  const box = { absolute: true };
  project(box, pin({ x: 0, y: -12 }));
  assert.deepEqual([box.top, box.shiftX, box.shiftY], [-12, -0.5, -0.5]);
  for (const x of [Infinity, NaN, -65537, 65537, '12', null, undefined, { toString: assert.fail }])
    assert.throws(() => pin({ x, y: 0 }), /^RangeError: Invalid dynamic transform$/);
  for (const zoom of [0, -1, 16.01, 0.009, '1) rotate(20deg'])
    assert.throws(() => photo({ x: 10, y: 4, zoom }), RangeError);
});

test('only complete numeric transform slots in unchanged intrinsic styles can pass the build audit', async (t) => {
  for (const expr of [
    'translate(${x}rem)', 'translate(${x}${y}px)', 'translate(1${x}px)', 'translate(${getX()}px)',
    'translate(${x})', '${name}(1)', 'scale(${x}, ${y})', 'rotate(${angle}deg)', 'scale(${x}) skew(1deg)',
  ]) assert.equal(guardAttributes('page.tsx', '<div style={{transform:`' + expr + '`}}/>'), undefined, expr);
  assert.equal(guardAttributes('page.tsx', '<Box style={{transform:`scale(${x})`}}/>'), undefined);
  const dir = await mkdtemp(join(import.meta.dirname, '.test-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const file = 'page.tsx';
  const original = example + '\nconst hand=<div style={{transform:`rotate(${angle}deg)`}}/>';
  const compiled = new Map([[file, { ...guardAttributes(file, original), original }]]);
  const inspect = async (text) => {
    await writeFile(join(dir, file), text);
    const diagnostics = [];
    await auditSources(dir, [file], diagnostics, compiled);
    return diagnostics.map((d) => d.feature);
  };
  assert.deepEqual(await inspect(original), ['div.style.transform']);
  assert.deepEqual(await inspect(original.replace('point.x', 'point.z')),
    ['div.style.transform', 'button.style.transform', 'div.style.transform']);
});

gcTest(import.meta.filename, 'accepted and rejected viewport updates release source objects', async () => {
  const { photo } = await compile();
  const refs = [];
  function update(i) {
    const point = { x: i, y: -i, zoom: i % 2 };
    refs.push(new WeakRef(point));
    if (point.zoom) photo(point);
    else assert.throws(() => photo(point), RangeError);
  }
  for (let i = 0; i < 1000; i++) update(i);
  await checkReleased(refs);
});
