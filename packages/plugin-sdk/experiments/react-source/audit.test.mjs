import assert from 'node:assert/strict';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { test } from 'node:test';

import { auditSources } from './audit.mjs';

async function inspect(t, code) {
  const dir = await mkdtemp(join(import.meta.dirname, '.test-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  await writeFile(join(dir, 'example.tsx'), code);
  const diagnostics = [];
  await auditSources(dir, ['example.tsx'], diagnostics);
  return diagnostics.map(({ line, feature }) => [line, feature]);
}

test('audit identifies local identifiers without masking real browser references', async (t) => {
  assert.deepEqual(
    await inspect(
      t,
      `function show(document) { return {document, title:document.title} }
function frame() { const window={}; return window; }
const keys={document: 'data', window:0};
const value=keys.document;
const missing=document.title;
const viewport={window};`,
    ),
    [
      [5, 'document'],
      [6, 'window'],
    ],
  );
});

test('audit checks actual inline declarations and flags dynamic or unknown constructs', async (t) => {
  assert.deepEqual(
    await inspect(
      t,
      `import {PluginSplitPane, PluginCodeEditor, Other} from '@netcatty/plugin-sdk/host-react';
const example=<table onContextMenu={open}><tbody><tr><td colSpan={2}>
<h4 style={{fontSize:14, fontWeight:500}}>Example</h4>
<pre style={{width:'100%', filter:'blur(2px)', color:choose(), ...rest}} />
<video onPointerOver={handler}/>
</td></tr></tbody></table>;`,
    ),
    [
      [1, 'Other'],
      [4, 'pre.style.color'],
      [4, 'pre.style'],
      [4, 'pre.style.filter'],
      [5, '<video>'],
      [5, 'video.onPointerOver'],
    ],
  );
});

test('only directly injected window calls leave the review list', async (t) => {
  assert.deepEqual(
    await inspect(
      t,
      `window.setTimeout(fn, 10);
window.addEventListener("pointermove",fn);
window.addEventListener("resize",fn);
window.removeEventListener("blur",fn,true);
window[method](fn);
window.getComputedStyle(ref);
const setup = window.setInterval;`,
    ),
    [3, 4, 5, 6, 7].map((n) => [n, 'window']),
  );
});

test('review keeps unsupported roles, unknown states and clipboard reads visible', async (t) => {
  assert.deepEqual(
    await inspect(
      t,
      `const a=<button role="tab" aria-selected={active===id} aria-pressed="mixed" />;
const b=<section role="tablist" aria-expanded={false}/>;
const c=<button role="unknown" aria-selected="mixed" aria-pressed={dynamic}/>;
navigator.clipboard.writeText("test");
navigator.clipboard.readText();`,
    ),
    [
      [3, 'button.role'],
      [3, 'button.aria-selected'],
      [3, 'button.aria-pressed'],
      [5, 'navigator'],
    ],
  );
});

test('number constraints require an explicit numeric type', async (t) => {
  assert.deepEqual(
    await inspect(
      t,
      `<form noValidate>
<input min={0} max={10} type="number" step="0.5" required />
<input type={'number'} step="any"/>
<button formNoValidate>Save</button>
<input type={unknown} min={1} />
<input type="text" max={5} />
</form>`,
    ),
    [
      [5, 'input.min'],
      [6, 'input.max'],
    ],
  );
});

test('only admits supported anchors, keyboard stops and decorative image attributes', async t => {
  assert.deepEqual(await inspect(t, `<div tabIndex={0}>
<button id="a-b_13" tabIndex={-1} />
<div tabIndex={32767} />
<img alt="" aria-hidden="true" />
<img aria-hidden={flag} />
<section aria-hidden="true" />
<button id="white space" />
<button id={id} />
<div id="unsupported" />
<div tabIndex={0.25} />
<div tabIndex={32768} />
<div tabIndex={-2} />
<div tabIndex={order} />
</div>`), [
    [5, 'img.aria-hidden'], [6, 'section.aria-hidden'], [7, 'button.id'], [8, 'button.id'],
    [9, 'div.id'], [10, 'div.tabIndex'], [11, 'div.tabIndex'], [12, 'div.tabIndex'], [13, 'div.tabIndex'],
  ]);
});

test('literal data attributes remain local, reserved markers and unknown expressions still require review', async t => {
  assert.deepEqual(await inspect(t, `const node = <section data-panel-id="a" data-enabled
  data-plugin-widget="unknown"
  data-value={external}
  data-Foo="bad" />`), [
    [2, 'section.data-plugin-widget'],
    [3, 'section.data-value'],
    [4, 'section.data-Foo'],
  ]);
});

test('tracks compact React button ids without trusting unrelated functions or arbitrary replacements', async t => {
  const warnings = await inspect(t, `import {useId as key} from 'react';
import {useId} from 'custom';
function Panel() {
  const a = key().replace(/[^a-zA-Z0-9_-]/g, '_');
  const b = key();
  let changed = key();
  const other = useId().replace(/[^a-zA-Z0-9_-]/g, '_');
  return <div>
    <button id={a}/><button id={b}/><button id={key()}/>
    <button id={other}/>
    <button id={changed}/>
    <button id={key().replace(/./g, 'x')}/>
    <button id={key().replace(/[^a-zA-Z0-9_-]/g, ' ')}/>
    <button id={key(1)}/>
  </div>
}
function More(key) {return <button id={key()}/>}
function Nested() {const {id} = key(); return <button id={id}/>}`);
  assert.deepEqual(warnings, [10, 11, 12, 13, 14, 17, 18].map(line => [line, 'button.id']));
});

test('anchor diagnostics reject type-only hooks and lossy sanitizers', async t => {
  const source = String.raw`import {useId, type useId as typeKey} from 'react';
import type {useId as erased} from 'react';
const page = <section>
  <button id={useId().replace(/[^A-Za-z_0-9]/g, '')} />
  <button id={useId().replace(/[^\w-]/g, '-')} />
  <button id={typeKey()} />
  <button id={erased()} />
  <button id={useId().replace(/[^a-zA-Z_]/g, '_')} />
  <button id={useId().replace(/[^a-zA-Z0-9]/g, '_')} />
</section>`;
  assert.deepEqual(await inspect(t, source), [6,7,8,9].map(line => [line, 'button.id']));
});
