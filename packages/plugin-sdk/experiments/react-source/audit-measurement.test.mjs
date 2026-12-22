import assert from 'node:assert/strict';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { test } from 'node:test';
import { auditSources } from './audit.mjs';

async function inspect(code) {
  const dir = await mkdtemp(join(import.meta.dirname, '.test-'));
  try {
    await writeFile(join(dir, 'sample.tsx'), code);
    const diagnostics = [];
    await auditSources(dir, ['sample.tsx'], diagnostics);
    return diagnostics.map((d) => d.feature);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
}

const component = `
  import {useRef as refHook} from 'react';
  function Timeline(){
    const plot = refHook<HTMLDivElement | null>(null);
    const read = () => {
      const pane = plot.current;
      if(!pane) return null;
      if (typeof window !== 'undefined' && typeof window.getComputedStyle === 'function') {
        if(window.getComputedStyle(pane).position === 'static') return null;
      }
      const box = pane.getBoundingClientRect();
      return [box.width, box.height, box.left, box.top];
    };
    useEffect(() => {
      const pane = plot.current;
      if (!pane) return;
      const zoom = () => read();
      pane.addEventListener('wheel', zoom, {passive:false});
      return () => pane.removeEventListener('wheel', zoom);
    }, []);
    return <section ref={plot}/>;
  }
`;
test('only a scoped measured ref with supported uses and a working no-window fallback passes', async () => {
  assert.deepEqual(await inspect(component), []);
  for (const [before, after] of [
    ["'react'", "'unknown'"],
    ['section', 'img'],
    ['ref={plot}', 'ref={plot} {...attrs}'],
    ['return <section', 'const stolen = {plot}; return <section'],
    ['return <section', 'leak(plot); return <section'],
    ['return <section ref={plot}/>', 'return <><section ref={plot}/><section ref={plot}/></>'],
    ['const pane', 'let pane'],
    ['if(!pane) return null;', ''],
    ['const pane', 'plot.current = fake; const pane'],
    ['box.width', 'box.toJSON()'],
    ['box.width', 'box'],
    ['position', 'display'],
    ['passive:false', 'capture:true'],
    ["'wheel'", "'click'"],
    ['return null;\n      }', 'return document.title;\n      }'],
  ]) {
    const diagnostics = await inspect(component.replace(before, after));
    assert.ok(diagnostics.includes('getBoundingClientRect'), after);
    assert.ok(
      diagnostics.some((s) => s.endsWith('.ref')),
      after,
    );
    assert.ok(diagnostics.includes('window'), after);
  }
  assert.deepEqual(await inspect(component + 'window.getComputedStyle(el); window.location;'), [
    'window',
    'window',
  ]);
});

test('click bounds are scoped to direct button handlers and known rectangle fields', async () => {
  const sample = `<button onClick={(ev) => {
    const bounds = ev.currentTarget.getBoundingClientRect();
    menu(Math.round(bounds.left), Math.round(bounds.bottom + 4));
  }}/>`;
  assert.deepEqual(await inspect(sample), []);
  for (const [before, after] of [
    ['button', 'div'],
    ['onClick', 'onPointerDown'],
    ['currentTarget', 'target'],
    ['(ev)', 'async (ev)'],
    ['(ev)', '(other)'],
    ['(ev)', '(...ev)'],
    ['const bounds', 'ev = other; const bounds'],
    ['const bounds', 'ev.currentTarget = fake; const bounds'],
    ['bounds.left', 'bounds.anything'],
    ['getBoundingClientRect()', 'getBoundingClientRect(1)'],
    ['const bounds', 'const cb = (ev) => ev.currentTarget.getBoundingClientRect(); const bounds'],
  ])
    assert.deepEqual(await inspect(sample.replace(before, after)), ['getBoundingClientRect'], after);
});

const route = 'onPointerMove={e=>move(e)} onPointerUp={e=>drop(e)} onPointerCancel={e=>end(e)}';
const gestures = `
  function Timeline(){
    const hit = (event) => event.currentTarget.setPointerCapture(event.pointerId);
    const mark = (ev, i) => ev.currentTarget.setPointerCapture(ev.pointerId);
    return <main onPointerDown={hit} ${route}>
      {items.map(i => <button onPointerDown={ev=>mark(ev, i)}/>)}
    </main>
  }`;
test('capture is scoped to the same pointer, mounted press handler and complete gesture route', async () => {
  assert.deepEqual(await inspect(gestures), []);
  assert.deepEqual(await inspect(gestures.replace('<button', '<button {...props}')), [
    'setPointerCapture',
    'spread props',
  ]);
  for (const [before, after, count] of [
    ['event.pointerId', 'other.pointerId', 1],
    ['ev.pointerId', '1', 1],
    ['(event) => event.currentTarget', '(event) => (event.pointerId = 4) && event.currentTarget', 1],
    ['onPointerDown={hit}', 'onClick={hit}', 1],
    ['mark(ev, i)', 'mark(elsewhere, i)', 1],
    ['<button', '<input', 1],
    ['return <main', 'share(mark);return <main', 1],
    ['return <main', 'const copy={hit};return <main', 1],
    ['onPointerCancel={e=>end(e)}', '', 2],
    ['onPointerUp={e=>drop(e)}', 'onPointerUp={null}', 2],
  ])
    assert.deepEqual(
      await inspect(gestures.replace(before, after)),
      Array(count).fill('setPointerCapture'),
      after,
    );
});

test('V1 isolated CSS preserves a scoped author fallback without inventing a window', async () => {
  const { guardAttributes } = await import('./compile-attributes.mjs');
  const legacy = '>=0.1.0-internal.1 <0.2.0';
  const compile = (code, api = legacy) => guardAttributes('timeline.tsx', code, api);
  const result = compile(component);
  assert.equal(result?.staticChecks.length, 1);
  assert.ok(!result.contents.includes('window.getComputedStyle'));
  // The local guard is the only rewritten statement. A normal click or
  // another ref must still see actual host coordinates.
  assert.ok(result.contents.includes('pane.getBoundingClientRect()'));
  for (const range of ['>=0.2.0 <0.3.0', '>=0.1.0', '*']) {
    assert.equal(compile(component, range), undefined);
  }
  for (const [from, to] of [
    ['function Timeline()', 'function Timeline(window)'],
    ['ref={plot}', 'ref={plot} style={{position:"relative"}}'],
    ['ref={plot}', 'ref={plot} {...options}'],
    ['getComputedStyle(pane)', 'getComputedStyle(other)'],
    ['return null;\n      }', 'return custom();\n      }'],
    ['position ===', 'position !=='],
    ['const pane', 'let pane'],
    ['return <section', 'escape(plot); return <section'],
  ]) assert.equal(compile(component.replace(from, to)), undefined, to);
});
