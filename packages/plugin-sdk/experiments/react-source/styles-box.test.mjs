import assert from 'node:assert/strict';
import { test } from 'node:test';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { compileRules } from './style.mjs';
import { indexRules } from './match.mjs';
import { themeVariables } from './styles-values.mjs';
import { box } from './layout.mjs';
import { project } from './projection.mjs';

test('calendar underline keeps its width when selected, and a headline rail scales independently', () => {
  const diagnostics = [];
  const match = indexRules(compileRules(`
    section { --w: 3px }
    button { border:0; border-bottom:var(--w) solid transparent }
    button[aria-selected=true] { border-bottom-color:#da5300 }
    aside { border-left:4px dashed #187aaa }
  `, 'planner.css', diagnostics));
  assert.deepEqual(diagnostics, []);
  const parent = match('section');
  const tab = (selected) => box(match('button', '', { 'aria-selected': selected }, parent));
  assert.deepEqual(tab(false), { border: 'bottom', borderWidthPx: 3, borderRgba: 0 });
  assert.deepEqual(tab(true), { ...tab(false), borderRgba: 0xda5300ff });
  const article = match('aside');
  const rail = box(article);
  assert.deepEqual(rail, { border: 'left', borderWidthPx: 4, dashed: true, borderRgba: 0x187aaaff });
  project(rail, article, { scale: 0.625 });
  assert.equal(rail.borderWidthPx, 2.5);
  const inline = match('aside', '', { style: { borderLeft: '2px solid #003355' } });
  assert.deepEqual(box(inline), { border: 'left', borderWidthPx: 2, borderRgba: 0x003355ff });
});

test('border widths are bounded and unsupported combinations remain visible', () => {
  const diagnostics = [];
  const match = indexRules(compileRules(`
    .valid { border:32px solid red }
    .too-wide { border:32.5px solid red }
    .negative { border-left:-1px solid red }
    .double { border-top:2px double red }
    .pair { border-left:2px solid red; border-right:3px solid green }
  `, 'widths.css', diagnostics));
  assert.equal(diagnostics.length, 5);
  for (const name of ['too-wide', 'negative', 'double']) assert.deepEqual(box(match('div', name)), {});
  const style = match('div', 'valid');
  const layout = box(style);
  assert.equal(layout.borderWidthPx, 32);
  project(layout, style, { scale: 3 });
  assert.equal(layout.borderWidthPx, 32);
  assert.equal(box({border:'1px solid red'}).borderWidthPx, undefined);
});

test('side colors follow the cascade without tinting another side or inventing borders', () => {
  const match = indexRules(
    compileRules(
      `
    section { --hot: #123456 }
    span { border-bottom: 1px solid transparent; border-color: #445566 }
    span:hover { border-bottom-color: var(--hot) }
    .reset { border: 1px solid #abc !important }
    .other { border: 0; border-left: 1px solid #890 }
    .override { border-bottom-color:#222; border-bottom: 1px solid #333 }
    .all { border-bottom-color:#111; border-color:#222 }
    .marker { border-left-color:var(--hot); }
    .marker:hover { border: 1px solid #bbb; border-left-color:var(--hot); }
  `,
      'box.css',
    ),
  );
  const parent = match('section', '');
  const target = (c, hover = false) => box(match('span', c, {}, parent, { hover }));
  assert.equal(target('').borderRgba, 0x445566ff);
  assert.equal(target('', true).borderRgba, 0x123456ff);
  assert.equal(target('').borderRgba, 0x445566ff);
  assert.equal(target('reset', true).borderRgba, 0xaabbccff);
  assert.equal(target('other', true).border, 'left');
  assert.equal(target('other', true).borderRgba, 0x889900ff);
  assert.equal(target('override').borderRgba, 0x333333ff);
  assert.equal(target('all').borderRgba, 0x222222ff);
  assert.equal(box(match('div', 'marker', {}, parent)).border, undefined);
  assert.equal(box(match('div', 'marker', {}, parent, { hover: true })).borderRgba, 0xbbbbbbff);
});

test('only uniform corners and measured squares have an exact circular radius', () => {
  const diagnostics = [];
  const match = indexRules(
    compileRules(
      `
    .square { width:var(--edge, 17px); height:17px; border-radius: 50%; cursor: pointer }
    .rect { width: 20px; height:12px; border-radius: 50%; cursor: zoom-in }
    .unknown { border-radius: 25%; }
    .mixed { border-radius: 0 0px 0 0px; }
    .top { border-radius: 5px 5px 0 0; }
  `,
      'radius.css',
      diagnostics,
    ),
  );
  const radius = (c, style = {}) => box(match('div', c, { style })).radiusPx;
  assert.equal(radius('square'), 8.5);
  assert.equal(radius('square', { '--edge': '31px' }), undefined);
  assert.equal(radius('rect'), undefined);
  assert.equal(radius('mixed'), 0);
  assert.equal(radius('top'), undefined);
  assert.equal(radius('unknown'), undefined);
  assert.equal(radius('unknown', { width: 12, height: 12 }), 3);
  assert.deepEqual(
    diagnostics.map((d) => d.feature),
    ['border-radius', 'cursor', 'border-radius', 'border-radius'],
  );
});

test('pixel flex bases apply to an in-flow item only along its parent main axis', () => {
  const diagnostics = [];
  const match = indexRules(
    compileRules(
      `
    section { display:flex; }
    .column { display:inline-flex; flex-direction:column; }
    .grid { display:grid; }
    span { flex:1 1 140px; min-width:80px }
    .fixed { flex: 0 0 64px; }
    .percent { flex:1 1 50%; }
    .basis { flex:1; flex-basis: 82px; }
    .reset { flex-basis: 99px; flex:1 1 auto; }
  `,
      'basis.css',
      diagnostics,
    ),
  );
  const child = (parent, style = {}, c = '') => box(match('span', c, { style }, match('section', parent)));
  assert.deepEqual(child('', { width: 0, height: 29 }), {
    width: 140,
    height: 29,
    minWidth: 80,
    flexGrow: 1,
    flexShrink: 1,
  });
  assert.deepEqual(child('column', { width: 43, height: 'auto' }, 'fixed'), {
    width: 43,
    height: 64,
    minWidth: 80,
    flexGrow: 0,
    flexShrink: 0,
  });
  assert.equal(child('', { width: 120 }).width, 120);
  assert.equal(child('', { width: '80%' }).width, '80%');
  assert.equal(child('column', { height: 120 }).height, 120);
  assert.deepEqual(child('', {}, 'basis'), { width: 82, minWidth: 80, flexGrow: 1, flexShrink: 1 });
  assert.equal(child('', {}, 'reset').width, undefined);
  assert.equal(child('', {}, 'percent').width, undefined);
  assert.equal(child('grid').width, undefined);
  assert.equal(child('', { position: 'absolute' }).width, undefined);
  assert.equal(child('', { display: 'none' }).width, undefined);
  assert.deepEqual(
    diagnostics.map((d) => d.feature),
    ['flex'],
  );
});

const monitorRevision = 'd2fa46fc8c50318e1898b60d85cb168e7276d01b';

function readStylesheet(plugin, revision) {
  const repo = resolve(import.meta.dirname, '../../../../../netcatty-' + plugin + '-plugin');
  return spawnSync('git', ['-C', repo, 'show', revision + ':src/style.css'], { encoding: 'utf8' });
}

test('V1 modal keeps the authored backdrop alpha separate from the card and its shadow', (t) => {
  const file = readStylesheet('monitor', monitorRevision);
  if (file.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
  const match = indexRules(compileRules(file.stdout, 'style.css'));
  // Compare authored sRGB values before composition. Captures can carry
  // different display profiles, which also change how the backdrop blends.
  for (const [theme, background, card, input] of [
    ['light', 0xf1f4f8ff, 0xffffffff, 0xedf0f4ff],
    ['dark', 0x121721ff, 0x181c25ff, 0x161b24ff],
  ]) {
    const root = match('div', 'nm-root', {}, null, { variables: themeVariables(theme) });
    const shade = match('div', 'nm-modal-backdrop', {}, root);
    const panel = match('div', 'nm-modal-card', {}, shade);
    assert.equal(box(root).backgroundRgba, background);
    assert.equal(box(shade).backgroundRgba, Math.round(255 * 0.42));
    assert.equal(box(panel).backgroundRgba, card);
    assert.equal(box(panel).shadow.colorRgba, Math.round(255 * 0.24));
    assert.equal(box(match('input', 'nm-input', {}, panel)).backgroundRgba, input);
  }
});

for (const [plugin, rev] of [
  ['monitor', monitorRevision],
  ['database', 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad'],
]) {
  test('V1 ' + plugin + ' active tabs and status indicators use the author palette and sizes', (t) => {
    const file = readStylesheet(plugin, rev);
    if (file.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
    const diagnostics = [];
    const match = indexRules(compileRules(file.stdout, 'style.css', diagnostics));
    const monitor = plugin === 'monitor';
    for (const theme of ['dark', 'light']) {
      const root = match('div', monitor ? 'nm-root' : 'ndb-workbench', { 'data-theme': theme }, null, {
        variables: themeVariables(theme),
      });
      const tab = monitor ? 'nm-tab' : 'ndb-tab';
      const active = monitor ? 'nm-tab-active' : 'is-active';
      const style = (c) => box(match('div', c, {}, root));
      assert.equal(style(tab).borderRgba, 0);
      assert.equal(style(tab).borderWidthPx, 2);
      assert.equal(style(tab + ' ' + active).borderWidthPx, 2);
      assert.equal(style(tab + ' ' + active).border, 'bottom');
      assert.equal(style(tab + ' ' + active).borderRgba, theme === 'dark' ? 0x38bdffff : 0x0088ffff);
      if (monitor) continue;
      assert.equal(style('ndb-banner ndb-banner-warn').borderRgba, 0xf59e0bff);
      assert.equal(style('ndb-banner ndb-banner-warn').borderWidthPx, 2);
      assert.equal(style('ndb-subtab is-active').borderWidthPx, 2);
      assert.equal(style('ndb-tab is-pinned').borderWidthPx, 2);
      const stage = match('div', 'ndb-graph-canvas-stage', {}, root);
      assert.equal(box(match('div', 'ndb-graph-edge-loop', {}, stage)).borderWidthPx, 2);
      assert.equal(style('ndb-online-dot').radiusPx, 3.5);
      assert.equal(style('ndb-graph-node').radiusPx, 16);
      const toolbar = match('div', 'ndb-toolbar ndb-mqtt-toolbar', {}, root);
      const input = box(match('input', 'ndb-input ndb-input-compact ndb-mono ndb-mqtt-topic', {}, toolbar));
      assert.equal(input.width, 150);
      assert.equal(input.minWidth, 110);
      assert.equal(box(match('div', 'ndb-mqtt-publish-controls', {}, toolbar)).width, 282);
    }
    assert.ok(
      !diagnostics.some(({ feature }) =>
        ['border-bottom-color', 'border-left-color', 'border-radius', 'flex'].includes(feature),
      ),
    );
    const lines = file.stdout.split('\n');
    assert.ok(!diagnostics.some(({ line, feature }) =>
      /^border(?:-bottom|-left)?$/.test(feature) && /border(?:-bottom|-left)?:\s*2px solid/.test(lines[line-1])));
  });
}
