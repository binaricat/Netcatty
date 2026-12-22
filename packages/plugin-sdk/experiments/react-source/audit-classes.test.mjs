import assert from 'node:assert/strict';
import { test } from 'node:test';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { auditSources } from './audit.mjs';
import { classUsage } from './audit-classes.mjs';
import { compileRules } from './style.mjs';

async function inspect(css, ...sources) {
  const dir = await mkdtemp(join(import.meta.dirname, '.test-'));
  try {
    const usage = classUsage(),
      diagnostics = [];
    const rules = compileRules(css, 'style.css', diagnostics, usage);
    // Evidence influences diagnostics only, never matching or style data.
    assert.deepEqual(rules, compileRules(css, 'style.css'));
    const files = sources.map((_, i) => i + '.tsx');
    await Promise.all(files.map((file, i) => writeFile(join(dir, file), sources[i])));
    await auditSources(dir, files, [], undefined, usage);
    usage.finish();
    return diagnostics.map((d) => d.feature);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
}

const sheet = 'form .memo, .note:focus {resize:vertical} .glyph {filter:brightness(0)}';
const base = '<form><textarea className="memo note"/><img className="glyph" /></form>;';

test('a selector needs the right subject for every branch and across all source files', async () => {
  assert.deepEqual(await inspect(sheet, base), []);
  assert.deepEqual(await inspect(sheet, base, '<main className="note"/>;'), ['resize']);
  assert.deepEqual(await inspect(sheet, base, '<aside className="glyph"/>;'), ['filter']);
  assert.deepEqual(await inspect(sheet, base, '<Other className="memo"/>;'), ['resize']);
  assert.deepEqual(await inspect('.memo div,.memo::before{resize:vertical}', base), ['resize']);
  assert.deepEqual(await inspect('.unused{resize:vertical}', base), ['resize']);
  assert.deepEqual(
    await inspect('img.x{filter:brightness(0)} textarea{resize:vertical}', '<div {...props}/>;'),
    [],
  );
});

test('finite choices include template fragments, local helpers and default class names', async () => {
  const code = [
    "function tone(v) { if (v) return 'yellow'; return 'red' }",
    "const name = flag ? 'memo note' : 'note';",
    'function SymbolView({className="glyph"}) {return <img className={className}/>}',
    '<form><SymbolView/><textarea className={name}/><b className={tone(v)}/>',
    '<button className={`tag-${open ? "on" : "off"}`}/></form>;',
  ].join('\n');
  assert.deepEqual(await inspect(sheet, code), []);
  assert.deepEqual(await inspect(sheet, code.replace('red', 'memo')), ['resize']);
  assert.deepEqual(await inspect(sheet, code.replace('off', 'off glyph')), ['filter']);
  assert.deepEqual(await inspect(sheet, code + 'const escape = SymbolView;'), ['resize', 'filter']);
});

test('inline fields and class selectors share the same resize directions', async () => {
  const dir = await mkdtemp(join(import.meta.dirname, '.test-'));
  try {
    await writeFile(
      join(dir, 'example.tsx'),
      `<main>
      <textarea style={{resize: edit ? 'vertical' : 'none'}} />
      <aside style={{resize:'vertical'}}/>
      <textarea style={{resize:'both'}}/>
    </main>`,
    );
    const diagnostics = [];
    await auditSources(dir, ['example.tsx'], diagnostics);
    assert.deepEqual(
      diagnostics.map((d) => d.feature),
      ['aside.style.resize', 'textarea.style.resize'],
    );
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test('uncertain author expressions never prove a class exclusive', async () => {
  for (const code of [
    '<div {...props}/>;',
    '<div className={external}/>;',
    '<div className={`tag-${external}`}/>;',
    'React.createElement("div",{className: "memo"});',
    '<b className="x&#32;memo"/>;',
    'function tone() {return external;} <b className={tone()}/>;',
    'function tone() {return "blue";} tone = external; <b className={tone()}/>;',
    'function View({className="blue"}) {className = external; return <b className={className}/>;} <View/>;',
    'const name = name; <b className={name}/>;',
    '<b className={`${a?"x":"y"}${b?"x":"y"}${c?"x":"y"}${d?"x":"y"}${e?"x":"y"}${f?"x":"y"}`}/>;',
  ])
    assert.deepEqual(await inspect(sheet, base, code), ['resize', 'filter'], code);
});
