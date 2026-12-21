import assert from 'node:assert/strict';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { test } from 'node:test';
import { transform } from 'esbuild';
import { auditSources } from './audit.mjs';
import { guardAttributes } from './compile-attributes.mjs';
import { checkedData } from './data-attributes.mjs';
import { createEventNode } from './events.mjs';
import { gcTest } from './gc-test.mjs';
import { indexRules } from './match.mjs';
import { compileRules } from './style.mjs';

const example = [
  'const React = { createElement: (_, props) => props };',
  'export function render(item, __ncCheckedData) {',
  '  return <article data-theme={item.theme()} data-row-id={item.id} data-active={item.active}',
  '    style={{width:`${item.size}px`}} />;',
  '}',
].join('\n');

async function renderFunction(code) {
  const { contents } = guardAttributes('sample.tsx', code);
  const built = await transform(contents, { loader: 'tsx', format: 'esm' });
  const js = built.code.replace(/source-probe\/(data-attributes|checked-length)/g,
    (_, name) => new URL('./' + name + '.mjs', import.meta.url).href);
  return (await import('data:text/javascript,' + encodeURIComponent(js))).render;
}

gcTest(import.meta.filename, 'local data checks run once, update both CSS and events and release inputs', async () => {
  const render = await renderFunction(example);
  const match = indexRules(compileRules('article[data-theme=dark][data-active=false] { color: #fff }', 'page.css'));
  const refs = [];
  let reads = 0;
  function frame(i) {
    const item = { theme() { reads++; return i % 2 ? 'dark' : 'light'; }, id: i, active: false, size: 25 };
    refs.push(new WeakRef(item));
    const attrs = render(item, assert.fail);
    const { target } = createEventNode('article', attrs);
    assert.equal(target.dataset.theme, i % 2 ? 'dark' : 'light');
    assert.equal(target.dataset.rowId, String(i));
    assert.equal(target.dataset.active, 'false');
    assert.equal(attrs.style.width, '25px');
    assert.equal(match('article', '', attrs).color, i % 2 ? '#fff' : undefined);
  }
  for (let i = 0; i < 100; i++) frame(i);
  assert.equal(reads, 100);
  await new Promise(resolve => setImmediate(resolve));
  await global.gc({ type: 'major', execution: 'async' });
  await global.gc({ type: 'major', execution: 'async' });
  assert(refs.every(ref => !ref.deref()));
});

test('dynamic data keeps null absent, refuses implicit conversion and does not echo contents', () => {
  for (const value of [null, undefined, true, 0, '中文']) assert.equal(checkedData(value), value);
  for (const value of [{ toString: assert.fail }, NaN, Infinity, ['private'], 'a'.repeat(131073)])
    assert.throws(() => checkedData(value), /^TypeError: Invalid dynamic data attribute$/);
});

test('only checked intrinsic attributes on the original source leave the review list', async t => {
  const path = await mkdtemp(join(import.meta.dirname, '.test-'));
  t.after(() => rm(path, { recursive: true, force: true }));
  const file = 'example.tsx';
  const original = example + '\nconst more = <div data-plugin-widget={kind} data-nc-view={id} data-x={{value}}/>;';
  const { data, sites } = guardAttributes(file, original);
  assert.deepEqual([...data.values()].map(item => item.key), ['data-theme', 'data-row-id', 'data-active']);
  const guarded = new Map([[file, { original, sites, data }]]);
  const inspect = async content => {
    await writeFile(join(path, file), content);
    const diagnostics = [];
    await auditSources(path, [file], diagnostics, guarded);
    return diagnostics.map(item => item.feature);
  };
  assert.deepEqual(await inspect(original), ['div.data-plugin-widget', 'div.data-nc-view', 'div.data-x']);
  assert((await inspect(original + '\n')).includes('article.data-theme'));
  assert.equal(guardAttributes(file, '<Widget data-theme={get()}/>'), undefined);
});
