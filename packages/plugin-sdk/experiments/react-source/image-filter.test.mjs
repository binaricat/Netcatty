import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { test } from 'node:test';
import { useState } from 'react';
import { classUsage } from './audit-classes.mjs';
import { auditSources } from './audit.mjs';
import { box, imageMask } from './layout.mjs';
import { indexRules } from './match.mjs';
import { jsx } from './runtime.mjs';
import { compileRules } from './style.mjs';
import { probe } from './virtual-probe.mjs';

test('image masks require a complete monotone filter chain with constant black or white output', () => {
  assert.equal(imageMask('BRIGHTNESS( +0% )INVERT( 100% )'), 'white');
  assert.equal(imageMask('brightness(1.4e-1) contrast(150%)'), 'black');
  assert.equal(imageMask('brightness(0) invert()'), 'white');
  assert.equal(imageMask('invert(1) brightness(0)'), 'black');
  for (const filter of [
    'brightness(17%) contrast(1.5)', 'brightness(0) invert(50%)', 'brightness(0) blur(1px)',
    'brightness(-1)', 'brightness(0 %)', 'brightness(0)invert(1.)', 'brightness(0)invert(1e999)',
    'brightness(0) extra', 'brightness(0)'.repeat(32),
  ]) assert.equal(imageMask(filter), undefined, filter);
});

test('filters apply to the image box and retain the authored alpha', () => {
  const diagnostics = [];
  const match = indexRules(compileRules(`
    img { border: 1px solid #102030aa; background: #12345680; filter: brightness(0) }
    img.bright { filter: brightness(0) invert(1) }
    img.reset { filter: none }
    img.partial { filter: brightness(.9) }
    img.same, span.same { filter: brightness(0) }
    .unproven { filter: brightness(0) }
    img.invalid { filter: brightness(0) url(unsafe) }
    button { filter: brightness(1.06); --plugin-mask: brightness(0) }
    img.dynamic { filter: var(--plugin-mask, blur(2px)) }
  `, 'paint.css', diagnostics));
  assert.deepEqual(diagnostics.map(d => [d.line, d.feature]), [5, 6, 7, 8, 9, 10].map(line => [line, 'filter']));
  for (const [name, rgb] of [['', 0], ['bright', 0xffffff00], ['reset', 0x12345600]]) {
    const style = box(match('img', name));
    assert.equal(style.backgroundRgba, rgb + 0x80);
    assert.equal(style.borderRgba, name === 'reset' ? 0x102030aa : rgb + 0xaa);
  }
});

test('image-only classes and intrinsic image styles require consistent tag evidence', async (t) => {
  const dir = await mkdtemp(join(import.meta.dirname, '.test-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  await writeFile(join(dir, 'example.tsx'), `const view = <section>
    <img className="badge icon" style={{filter:'brightness(0) invert(100%)'}}/>
    <img style={{filter:'brightness(.92)'}}/>
    <div className="icon" style={{filter:'brightness(0)'}}/>
  </section>`);
  const classes = classUsage();
  const diagnostics = [];
  compileRules('.badge {filter:brightness(0)}\n.icon {filter:brightness(0)}', 'paint.css', diagnostics, classes);
  await auditSources(dir, ['example.tsx'], diagnostics, undefined, classes);
  classes.finish();
  assert.deepEqual(diagnostics.map(d => [d.file, d.line, d.feature]), [
    ['example.tsx', 3, 'img.style.filter'],
    ['example.tsx', 4, 'div.style.filter'],
    ['paint.css', 2, 'filter'],
  ]);
});

test('changing the mask reuses the same asset without retaining old nodes', () => {
  const filters = ['brightness(0)', 'brightness(0) invert(1)', 'none'];
  const page = probe(() => {
    const [i, set] = useState(0);
    return jsx('img', {
      src: 'asset:assets/card.png', style: { filter: filters[i] }, onClick: () => set((i + 1) % 3),
    });
  }, 'Image');
  try {
    for (let i = 0; i < 100; i++) {
      assert.equal(page.area.props.src, 'asset:assets/card.png');
      assert.equal(page.area.props.maskColor, ['black', 'white', undefined][i % 3]);
      page.send('click');
    }
    assert.equal(page.peak(), 1);
  } finally {
    page.close();
  }
});

test('pinned V1 icons use active theme, hover and disabled states', (t) => {
  const repo = resolve(import.meta.dirname, '../../../../../netcatty-database-plugin');
  const rev = 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad';
  const stylesheet = spawnSync('git', ['-C', repo, 'show', rev + ':src/style.css'], { encoding: 'utf8' });
  if (stylesheet.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
  const match = indexRules(compileRules(stylesheet.stdout, 'style.css'));
  for (const theme of ['light', 'dark']) {
    const root = match('div', 'ndb-workbench', { 'data-theme': theme });
    const icon = (kind, hover, disabled) => {
      const button = match('button', 'ndb-btn-' + kind, { disabled }, root, { hover });
      return imageMask(match('img', 'host-icon', {}, button).filter);
    };
    assert.equal(icon('primary'), theme === 'dark' ? 'black' : 'white');
    for (const kind of ['ok', 'danger']) {
      assert.equal(icon(kind, true), 'white');
      assert.equal(icon(kind, false), undefined);
      assert.equal(icon(kind, true, true), undefined);
    }
  }
});
