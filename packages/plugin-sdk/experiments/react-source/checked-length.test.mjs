import { gcTest } from './gc-test.mjs';
import assert from 'node:assert/strict';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { test } from 'node:test';
import { transform } from 'esbuild';
import { auditSources } from './audit.mjs';
import { checkedLength } from './checked-length.mjs';
import { guardAttributes } from './compile-attributes.mjs';
import { box } from './layout.mjs';

test('checked inline lengths match the native size limits and percentage precision', () => {
  const percent = (n) => checkedLength`${n}%`;
  const px = (n) => checkedLength`${n}px`;
  assert.deepEqual(box({ width: percent(100 / 3), height: px(65536), 'padding-left': px(2.5) }), {
    width: '33.333%',
    height: 65536,
    pl: 2.5,
  });
  assert.equal(percent(100), '100%');
  assert.equal(px(0), '0px');
  assert.equal(px(1e-7), '0px');
  assert.throws(() => percent(100.000001), RangeError);
  for (const raw of [undefined, NaN, -1, Infinity, 65537, 'private', { toString: assert.fail }]) {
    for (const check of [percent, px])
      assert.throws(() => check(raw), /^RangeError: Invalid dynamic style length$/);
  }
});

const example = [
  'const React = { createElement: (_, props) => props.style };',
  'export function render(item, __ncCheckedLength) {',
  '  return <div style={{width:`${item.value}%`,paddingLeft:`${item.depth * 8}px`}}/>;',
  '}',
].join('\n');

gcTest(import.meta.filename, 'bundled JSX checks each read once, including in shadowed scopes, without retaining author objects', async () => {
  const { contents, sites } = guardAttributes('example.tsx', example);
  assert.deepEqual(
    [...sites.values()].map((s) => [s.line, s.key, s.unit]),
    [
      [3, 'width', '%'],
      [3, 'paddingLeft', 'px'],
    ],
  );
  const { code } = await transform(contents, { loader: 'tsx', format: 'esm' });
  const url = new URL('./checked-length.mjs', import.meta.url).href;
  const { render } = await import(
    'data:text/javascript,' + encodeURIComponent(code.replace('source-probe/checked-length', url))
  );
  let reads = 0;
  assert.deepEqual(
    render(
      {
        depth: 3,
        get value() {
          reads++;
          return 50;
        },
      },
      assert.fail,
    ),
    { width: '50%', paddingLeft: '24px' },
  );
  assert.equal(reads, 1);
  const refs = [];
  function frame(n) {
    const item = { value: n, depth: 1 };
    refs.push(new WeakRef(item));
    if (n > 100) assert.throws(() => render(item), RangeError);
    else assert.equal(render(item).width, n + '%');
  }
  for (let i = 0; i < 100; i++) {
    frame(i);
    frame(i + 101);
  }
  await new Promise((resolve) => setImmediate(resolve));
  await global.gc({ type: 'major', execution: 'async' });
  await global.gc({ type: 'major', execution: 'async' });
  assert(refs.every((ref) => !ref.deref()));
});

test('only the exact guarded input is accounted for separately from unresolved styles', async (t) => {
  const dir = await mkdtemp(join(import.meta.dirname, '.test-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const file = 'example.tsx';
  const inspect = async (guarded) => {
    const diagnostics = [];
    await auditSources(dir, [file], diagnostics, guarded);
    return diagnostics.map((item) => item.feature);
  };
  const original = example + '\nconst extra=<div style={{height:`${item.height}rem`}}/>';
  await writeFile(join(dir, file), original);
  const guards = new Map([[file, { original, sites: guardAttributes(file, original).sites }]]);
  const plain = ['div.style.width', 'div.style.paddingLeft', 'div.style.height'];
  assert.deepEqual(await inspect(), plain);
  assert.deepEqual(await inspect(guards), ['div.style.height']);
  assert.equal(await readFile(join(dir, file), 'utf8'), original);
  await writeFile(join(dir, file), original.replace('item.value', 'item.other'));
  assert.deepEqual(await inspect(guards), plain);
  for (const markup of [
    '<Card style={{width:`${x}px`}}/>',
    '<div style={{paddingRight:`${x}%`}}/>',
    '<div style={{height:`${a}${b}px`}}/>',
    '<div style={{top:`${a}px`}}/>',
    '<div style={{height:`${ok ? x : "-1"}px`}}/>',
    '<div style={{height:`${-1}px`}}/>',
    '<div style={{height:`${x()}px`}}/>',
    '<div style={{width:`${x}vw`}}/>',
  ])
    assert.equal(guardAttributes(file, markup), undefined);
});

test('clamped readings use the same runtime limits, even with optional data and fallback', async () => {
  const code = [
    'const React = { createElement: (_, props) => props.style.width };',
    'export function render(sample) {',
    '  return <div style={{width:`${Math.max(1, Math.min(100, sample?.load ?? 0))}%`}}/>;',
    '}',
  ].join('\n');
  const { contents, sites } = guardAttributes('example.tsx', code);
  assert.equal(sites.size, 1);
  const result = await transform(contents, { loader: 'tsx', format: 'esm' });
  const url = new URL('./checked-length.mjs', import.meta.url).href;
  const { render } = await import(
    'data:text/javascript,' + encodeURIComponent(result.code.replace('source-probe/checked-length', url))
  );
  assert.equal(render(null), '1%');
  assert.equal(render({ load: 42.5 }), '42.5%');
  assert.equal(render({ load: 105 }), '100%');
  assert.throws(() => render({ load: NaN }), RangeError);
});
