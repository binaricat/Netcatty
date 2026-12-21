import assert from 'node:assert/strict';
import { test } from 'node:test';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { compileRules } from './style.mjs';
import { indexRules } from './match.mjs';
import { typography } from './layout.mjs';
import { scaleText } from './projection.mjs';
import { bindEnvironment, jsx, registerHostReactView } from './runtime.mjs';

function render(css, page) {
  let listener, tree;
  const views = {
    onDidReceiveMessage(_, callback) {
      listener = callback;
      return {
        dispose() {
          listener = null;
        },
      };
    },
    postMessage(_, message) {
      tree = message.ops.find((op) => op.op === 'insert')?.node ?? tree;
    },
  };
  bindEnvironment(views, { theme: 'light' });
  const view = registerHostReactView(views, 'test', page, compileRules(css, 'screen.css'));
  try {
    listener({ kind: 'host-ui.open', instanceId: 'page' });
    return tree;
  } finally {
    view.dispose();
  }
}

// Electron system-ui reference: 218.31px -> 205.35px in a 212px album
// title, 122.60px -> 132.35px in a 127px shopping list. Both change lines.
test('negative album heading spacing survives a child font-size change', () => {
  const page = render(
    'section{letter-spacing:-.03em;font-size:24px} strong{font-size:18px} small{letter-spacing:normal}',
    () =>
      jsx('section', {
        children: [
          jsx('h1', { children: 'Autumn photographs' }, 'title'),
          jsx('strong', { children: 'October' }, 'month'),
          jsx('small', { children: '17 pictures' }, 'count'),
        ],
      }),
  );
  const [title, month, count] = page.children;
  assert.equal(title.props.letterSpacingPx, -0.72);
  assert.equal(month.props.fontSize, 18);
  assert.equal(month.props.letterSpacingPx, -0.72);
  assert.equal(count.props.letterSpacingPx, undefined);
});

test('shopping list scales positive spacing once and keeps it on Text alone', () => {
  const page = render(
    'section{--tracking:0.05em;letter-spacing:var(--tracking);font-size:13px;transform:scale(2)}',
    () =>
      jsx('section', {
        children: [
          jsx('span', { children: 'BREAD AND HONEY' }, 'label'),
          jsx('span', { children: 'Milk', style: { letterSpacing: -0.25 } }, 'milk'),
          jsx('input', { value: '2' }, 'quantity'),
          jsx('select', { children: jsx('option', { children: 'kg' }) }, 'unit'),
          jsx('textarea', { value: 'notes' }, 'notes'),
        ],
      }),
  );
  const [label, milk, ...fields] = page.children;
  assert.equal(label.kind, 'Text');
  assert.equal(label.props.letterSpacingPx, 1.3);
  assert.equal(milk.props.letterSpacingPx, -0.5);
  for (const node of [page, ...fields]) assert.ok(!Object.hasOwn(node.props, 'letterSpacingPx'));
});

test('generated text inherits the computed spacing and explicit native field selectors stay diagnostic', () => {
  const css = `
    section { letter-spacing: .05em; }
    section::before { content: "*"; font-size: 10px; }
    input, select, textarea { letter-spacing: .3px; }
  `;
  const warnings = [];
  compileRules(css, 'screen.css', warnings);
  assert.deepEqual(
    warnings.map((w) => w.feature),
    ['letter-spacing on input', 'letter-spacing on select', 'letter-spacing on textarea'],
  );
  const tree = render(css, () => jsx('section', { children: 'Notice' }));
  assert.equal(tree.children[0].props.letterSpacingPx, 0.8);
  assert.equal(tree.children[1].props.letterSpacingPx, 0.8);
});

test('generated captions scale once with surrounding text and their own transform', () => {
  const tree = render(
    `
      section { transform: scale(1.5); font-size: 14px; letter-spacing: -.05em; }
      section::before { content: "Sale"; width: 50px; font-size: 10px; }
      section::after { content: "!"; transform: scale(2); letter-spacing: 0.5px; }
    `,
    () => jsx('section', { children: 'Jacket' }),
  );
  const [start, price, end] = tree.children.map((node) => node.props);
  assert.equal(start.layout.width, 75);
  assert.deepEqual([start.fontSize, price.fontSize, end.fontSize], [15, 21, 42]);
  assert.equal(start.letterSpacingPx, price.letterSpacingPx);
  assert.ok(Math.abs(start.letterSpacingPx + 1.05) < 1e-6);
  assert.equal(end.letterSpacingPx, 1.5);
});

test('spacing resets, inherited computed pixels, valid ranges and diagnostics', () => {
  const warnings = [];
  const match = indexRules(
    compileRules(
      `
    main {font-size: 20px; letter-spacing: +.1em}
    span {font-size: 10px}
    .local {letter-spacing: .1em}
    .parent {letter-spacing: inherit}
    .unset {letter-spacing: unset}
    .default {letter-spacing: initial}
    .zero {letter-spacing: 0}
    .neg {letter-spacing: -16px}
    .pos {letter-spacing: 64px}
    .bad {letter-spacing: 64.01px}
    .small {letter-spacing: -16.01px}
    .huge {letter-spacing: 4em; font-size: 20px}
    .percent {letter-spacing: 1%}
    .unitless {letter-spacing: 3}
    .missing {letter-spacing: var(--unknown)}
  `,
      'spacing.css',
      warnings,
    ),
  );
  const parent = match('main');
  const text = (cls) => typography('span', match('span', cls, {}, parent));
  assert.deepEqual(
    ['parent', 'unset', '', 'local'].map((c) => text(c).letterSpacingPx),
    [2, 2, 2, 1],
  );
  for (const c of ['default', 'zero']) assert.equal(text(c).letterSpacingPx, undefined);
  assert.equal(scaleText(text('neg'), 2).letterSpacingPx, -16);
  assert.equal(scaleText(text('pos'), 2).letterSpacingPx, 64);
  for (const c of ['bad', 'small', 'huge', 'percent', 'unitless', 'missing'])
    assert.equal(text(c).letterSpacingPx, 2);
  assert.deepEqual(
    warnings.map((w) => w.feature),
    Array(6).fill('letter-spacing'),
  );
});

for (const [plugin, revision, expected] of [
  [
    'monitor',
    'd2fa46fc8c50318e1898b60d85cb168e7276d01b',
    {
      'nm-brand-title': -0.135,
      'nm-section-label': 0.525,
      'nm-page-title': -0.225,
      'nm-kpi-value': -0.36,
    },
  ],
  [
    'database',
    'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad',
    {
      'ndb-ssh-mini': 0.4,
      'ndb-ro-mini': 0.4,
      'ndb-palette-group-label': 0.5,
      'ndb-graph-edge-label': 0.285,
      'ndb-bi-section-label': 0.44,
      'ndb-bi-kpi-label': 0.44,
      'ndb-bi-kpi-value': -0.32,
    },
  ],
]) {
  test('pinned V1 ' + plugin + ' letter spacing under both themes', (t) => {
    const repo = resolve(import.meta.dirname, '../../../../../netcatty-' + plugin + '-plugin');
    const file = spawnSync('git', ['-C', repo, 'show', revision + ':src/style.css'], { encoding: 'utf8' });
    if (file.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
    const diagnostics = [];
    const match = indexRules(compileRules(file.stdout, 'src/style.css', diagnostics));
    assert.deepEqual(
      diagnostics.filter((d) => d.feature === 'letter-spacing'),
      [],
    );
    const monitor = plugin === 'monitor';
    for (const theme of ['light', 'dark']) {
      const root = match('div', monitor ? 'nm-root' : 'ndb-workbench', { 'data-theme': theme });
      for (const [cls, spacing] of Object.entries(expected)) {
        const style = match('span', cls, {}, root);
        assert.ok(Math.abs(typography('span', style).letterSpacingPx - spacing) < 1e-6, cls);
      }
      if (!monitor) {
        const hero = match('header', 'ndb-welcome-hero', {}, root);
        const title = match('h1', '', {}, hero);
        assert.equal(typography('h1', title).letterSpacingPx, -0.42);
        const desc = match('p', 'ndb-welcome-desc', {}, hero);
        assert.equal(typography('p', desc).letterSpacingPx, undefined);
      }
    }
  });
}
