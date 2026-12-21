import assert from 'node:assert/strict';
import { test } from 'node:test';
import { mkdtemp, mkdir, rm, symlink, writeFile, readFile, cp } from 'node:fs/promises';
import { spawnSync } from 'node:child_process';
import { join, resolve } from 'node:path';
import { compileRules } from './style.mjs';
import { auditSources } from './audit.mjs';
import { classUsage } from './audit-classes.mjs';
import { formatReleaseFailure, isHintDiagnostic, partitionDiagnostics } from './release-gate.mjs';

function classifyCss(css) {
  const all = [];
  compileRules(css, 'test.css', all);
  return partitionDiagnostics(all);
}

test('pointer-events supports auto and none on non-form-controls and blocks form controls or SVG modes', () => {
  const ok = classifyCss(`
    .overlay { pointer-events: none; }
    .interactive { pointer-events: auto; }
    input.live { pointer-events: auto; }
  `);
  assert.deepEqual(ok.diagnostics, []);
  assert.deepEqual(ok.hints, []);

  const bad = classifyCss(`
    input.locked { pointer-events: none; }
    textarea { pointer-events: none; }
    select { pointer-events: none; }
    .svg { pointer-events: visiblePainted; }
    .all { pointer-events: all; }
  `);
  assert.deepEqual(
    bad.diagnostics.map((d) => [d.line, d.feature]),
    [
      [2, 'pointer-events'],
      [3, 'pointer-events'],
      [4, 'pointer-events'],
      [5, 'pointer-events'],
      [6, 'pointer-events'],
    ],
  );
  assert.deepEqual(bad.hints, []);
});

test('z-index recognizes unconditional absolute base classes, absolute modifiers as hints, and blocks in-flow stacking', () => {
  const res = classifyCss(`
    .node { position: absolute; z-index: 3; }
    .node:hover { z-index: 5; }
    .node.selected { z-index: 7; }
    .drawer { display: flex; z-index: 20; }
    .drawer.overlay { position: absolute; z-index: 30; }
    .reset { position: absolute; }
    .reset.static { position: relative; }
    .reset.top { z-index: 4; }
    .relative-box { position: relative; z-index: 10; }
    .orphan { z-index: 9; }
    .bad-num { position: absolute; z-index: 1.5; }
  `);
  assert.deepEqual(
    res.diagnostics.map((d) => [d.line, d.feature]),
    [
      [9, 'z-index'],
      [10, 'z-index'],
      [11, 'z-index'],
      [12, 'z-index'],
    ],
  );
  assert.deepEqual(
    res.hints.map((h) => [h.line, h.feature, h.requested]),
    [[5, 'z-index', '20']],
  );
});

test('will-change, text-shadow, vertical-align, and IACVT bare-HSL colors classify hints cleanly and reject invalid values', () => {
  const res = classifyCss(`
    .ok-hints {
      will-change: transform;
      will-change: transform, opacity;
      text-shadow: 0 1px 2px hsl(var(--background)), 0 0 4px rgba(0, 0, 0, 0.4);
      vertical-align: middle;
      background: var(--unset-chip-bg, var(--card));
    }
    .ok-direct {
      text-shadow: none;
      vertical-align: baseline;
    }
    td.cell, th.cell { vertical-align: middle; }
    .bad {
      will-change: filter;
      will-change: 10px;
      text-shadow: 1em 1em red;
      text-shadow: 0 0 -2px #000;
      vertical-align: 4px;
      vertical-align: sub;
      background: linear-gradient(#000, #fff);
      background: var(--totally-undefined);
      background: 220 22% 12%;
    }
  `);
  assert.deepEqual(
    res.hints.map((h) => [h.line, h.feature]),
    [
      [3, 'will-change'],
      [4, 'will-change'],
      [5, 'text-shadow'],
      [6, 'vertical-align'],
      [7, 'background'],
    ],
  );
  assert.deepEqual(
    res.diagnostics.map((d) => [d.line, d.feature]),
    [
      [15, 'will-change'],
      [16, 'will-change'],
      [17, 'text-shadow'],
      [18, 'text-shadow'],
      [19, 'vertical-align'],
      [20, 'vertical-align'],
      [21, 'background'],
      [22, 'background'],
      [23, 'background'],
    ],
  );
});

test('outline-offset, percentage absolute insets, border triangles, mixed grids, and sized inline-block separate hints from blocking errors', () => {
  const res = classifyCss(`
    .btn:focus-visible { outline: 2px solid hsl(var(--ring)); outline-offset: -1px; }
    .swatch.active { outline: 2px solid #36c; outline-offset: 2px; }
    .bad-offset-no-outline { outline-offset: 2px; }
    .bad-offset-huge { outline: 2px solid #36c; outline-offset: 40px; }
    .bad-offset-frac { outline: 2px solid #36c; outline-offset: 1.5px; }
    .pin { position: absolute; left: 50%; top: 100%; }
    .bad-pct-rel { position: relative; top: 50%; }
    .bad-pct-vh { position: absolute; top: 50vh; }
    .tri { width: 0; height: 0; border-top: 3.5px solid transparent; border-bottom: 3.5px solid transparent; border-left: 6px solid #084; }
    .bad-tri-size { width: 20px; height: 10px; border-top: 2px solid transparent; border-left: 4px solid #084; }
    .bad-tri-two-solid { width: 0; height: 0; border-top: 4px solid #f00; border-left: 4px solid #00f; }
    .grid-auto { display: grid; grid-template-columns: minmax(0, 1.3fr) auto 28px; }
    .grid-bad { display: grid; grid-template-columns: subgrid; }
    .bar { display: inline-block; width: 54px; height: 5px; overflow: hidden; }
    .bad-inline { display: inline-block; }
    .bad-display { display: contents; }
  `);
  assert.deepEqual(
    res.diagnostics.map((d) => [d.line, d.feature]),
    [
      [4, 'outline-offset'],
      [5, 'outline-offset'],
      [6, 'outline-offset'],
      [8, 'top'],
      [9, 'top'],
      [11, 'border-top'],
      [11, 'border-left'],
      [12, 'border-top'],
      [12, 'border-left'],
      [14, 'grid-template-columns'],
      [16, 'display'],
      [17, 'display'],
    ],
  );
  assert.deepEqual(
    res.hints.map((h) => [h.line, h.feature]),
    [
      [2, 'outline-offset'],
      [3, 'outline-offset'],
      [7, 'left'],
      [7, 'top'],
      [10, 'border-top'],
      [10, 'border-bottom'],
      [10, 'border-left'],
      [13, 'grid-template-columns'],
      [15, 'display'],
    ],
  );
});

test('filter and half-turn transform use observed image evidence safely and still block invalid uses', async (t) => {
  const dir = await mkdtemp(join(import.meta.dirname, '.test-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  await writeFile(
    join(dir, 'view.tsx'),
    [
      'export function View({ level, x }: any) {',
      '  return (',
      '    <div className={`card card-${level}`}>',
      '      <img className="glyph" src="a.svg" alt="" />',
      '      <img className="mixed" src="b.svg" alt="" />',
      '      <div className="mixed" />',
      '      <div className={`sneaky ${x}`} />',
      '      <img className="sneaky" src="c.svg" alt="" />',
      '    </div>',
      '  );',
      '}',
    ].join('\n'),
  );
  const usage = classUsage();
  const all = [];
  compileRules(
    `
      .btn:hover { filter: brightness(1.06); }
      .glyph { filter: brightness(0) invert(1); transform: rotate(180deg); }
      img.direct-flip { transform: rotate(180deg); }
      img.partial { filter: brightness(0.9); }
      .mixed { filter: brightness(0); transform: rotate(180deg); }
      .sneaky { filter: brightness(0); }
      .unused { filter: brightness(0); }
      .blur { filter: blur(2px); }
      .tilt { transform: rotate(45deg); }
    `,
    'style.css',
    all,
    usage,
  );
  await auditSources(dir, ['view.tsx'], all, undefined, usage);
  usage.finish();
  const { diagnostics, hints } = partitionDiagnostics(all);
  assert.deepEqual(
    hints.map((h) => [h.line, h.feature]),
    [
      [2, 'filter'],
      [3, 'filter'],
      [3, 'transform'],
    ],
  );
  assert.deepEqual(
    diagnostics.map((d) => [d.line, d.feature]),
    [
      [5, 'filter'],
      [6, 'filter'],
      [6, 'transform'],
      [7, 'filter'],
      [8, 'filter'],
      [9, 'filter'],
      [10, 'transform'],
    ],
  );
});

test('aria-hidden certifies cross-file decorative components, hints mapped decorative subtrees, and blocks interactive/opaque children', async (t) => {
  const dir = await mkdtemp(join(import.meta.dirname, '.test-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  await writeFile(
    join(dir, 'Icon.tsx'),
    'export function Icon({ name }: { name: string }) { return <img src={`asset:${name}.svg`} alt="" />; }',
  );
  await writeFile(
    join(dir, 'Action.tsx'),
    'export function Action() { return <button type="button">Go</button>; }',
  );
  await writeFile(
    join(dir, 'page.tsx'),
    [
      "import React from 'react';",
      "import { Icon } from './Icon';",
      "import { Action } from './Action';",
      'export function Page({ items, edges }: any) {',
      '  return (',
      '    <section>',
      '      <span aria-hidden="true"><Icon name="db" /></span>',
      '      <div aria-hidden="true">',
      '        {edges.map((e: any) => (',
      '          <React.Fragment key={e.id}>',
      '            <div className="line"><span className="tip" /></div>',
      '            {e.show && <span className="lbl">{e.type}</span>}',
      '          </React.Fragment>',
      '        ))}',
      '      </div>',
      '      <span aria-hidden="true"><Action /></span>',
      '      <div aria-hidden="true">{edges.map((e: any) => <button key={e.id}>{e.type}</button>)}</div>',
      '      <div aria-hidden="true">{edges.map((e: any) => <span key={e.id}>{e.children}</span>)}</div>',
      '      <span aria-hidden="true">{items}</span>',
      '    </section>',
      '  );',
      '}',
    ].join('\n'),
  );
  const all = [];
  await auditSources(dir, ['Icon.tsx', 'Action.tsx', 'page.tsx'], all);
  const { diagnostics, hints } = partitionDiagnostics(all);
  assert.deepEqual(
    hints.map((h) => [h.file, h.line, h.feature]),
    [['page.tsx', 8, 'div.aria-hidden']],
  );
  assert.deepEqual(
    diagnostics.map((d) => [d.file, d.line, d.feature]),
    [
      ['page.tsx', 16, 'span.aria-hidden'],
      ['page.tsx', 17, 'div.aria-hidden'],
      ['page.tsx', 18, 'div.aria-hidden'],
      ['page.tsx', 19, 'span.aria-hidden'],
    ],
  );
});

test('inline translate+rotate numeric templates classify as hints while standalone rotate, skew, and dynamic calls stay blocking', async (t) => {
  const dir = await mkdtemp(join(import.meta.dirname, '.test-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  await writeFile(
    join(dir, 'graph.tsx'),
    [
      'export function Graph({ edge, angle, fn }: any) {',
      '  return (',
      '    <div>',
      '      <div style={{ transform: `translate(${edge.x}px, ${edge.y}px) rotate(${edge.deg}deg)` }} />',
      '      <span style={{ transform: `translate(${edge.x}px, ${edge.y}px) translate(-50%, -50%) rotate(${edge.deg}deg)` }} />',
      '      <div style={{ transform: `rotate(${angle}deg)` }} />',
      '      <div style={{ transform: `translate(${edge.x}px, ${edge.y}px) skew(${angle}deg)` }} />',
      '      <div style={{ transform: `translate(${edge.x}px, ${edge.y}px) rotate(${fn()}deg)` }} />',
      '      <button style={{ transform: `translate(${edge.x}px, ${edge.y}px) rotate(${edge.deg}deg)` }} />',
      '    </div>',
      '  );',
      '}',
    ].join('\n'),
  );
  const all = [];
  await auditSources(dir, ['graph.tsx'], all);
  const { diagnostics, hints } = partitionDiagnostics(all);
  assert.deepEqual(
    hints.map((h) => [h.line, h.feature]),
    [
      [4, 'div.style.transform'],
      [5, 'span.style.transform'],
    ],
  );
  assert.deepEqual(
    diagnostics.map((d) => [d.line, d.feature]),
    [
      [6, 'div.style.transform'],
      [7, 'div.style.transform'],
      [8, 'div.style.transform'],
      [9, 'button.style.transform'],
    ],
  );
});

test('formatReleaseFailure includes every blocking location and alternative, and symlinked project paths guard checkedLengths', async (t) => {
  const msg = formatReleaseFailure(
    [
      { file: 'src/a.css', line: 3, column: 2, feature: 'filter', layer: 'render' },
      { file: 'src/b.tsx', line: 9, column: 4, feature: 'window' },
    ],
    '/tmp/out.diagnostics.json',
  );
  assert.match(msg, /blocked by 2 unsupported constructs/);
  assert.match(msg, /src\/a\.css:3:2 filter — /);
  assert.match(msg, /src\/b\.tsx:9:4 window — /);
  assert.match(msg, /\/tmp\/out\.diagnostics\.json/);
  assert.equal(isHintDiagnostic({ fallback: 'platform-default' }), true);
  assert.equal(isHintDiagnostic({ feature: 'filter' }), false);

  if (process.platform === 'win32') return;
  const here = import.meta.dirname;
  const temp = await mkdtemp(join(here, '.test-'));
  t.after(() => rm(temp, { recursive: true, force: true }));
  const realProj = join(temp, 'real');
  const linkedProj = join(temp, 'linked');
  await mkdir(join(realProj, 'src'), { recursive: true });
  await cp(
    resolve(here, '../../../../examples/plugins/source-notebook/netcatty.plugin.json'),
    join(realProj, 'netcatty.plugin.json'),
  );
  await writeFile(
    join(realProj, 'src/index.tsx'),
    'export function Meter({ pct }: { pct: number }) { return <div style={{ width: `${pct}%` }} />; }\nexport default { activate() {} };',
  );
  await symlink(realProj, linkedProj);
  const out = join(temp, 'meter.ncpkg');
  const run = spawnSync(process.execPath, [join(here, 'build.mjs'), linkedProj, out, '--release'], {
    encoding: 'utf8',
  });
  assert.equal(run.status, 0, run.stderr);
  const report = JSON.parse(await readFile(out + '.diagnostics.json', 'utf8'));
  assert.deepEqual(report.diagnostics, []);
  assert.equal(report.checkedLengths.length, 1);
  assert.equal(report.checkedLengths[0].file, 'src/index.tsx');
});
