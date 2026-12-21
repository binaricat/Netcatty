import assert from 'node:assert/strict';
import { setImmediate } from 'node:timers/promises';
import { execFileSync, spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { test } from 'node:test';
import { compileRules } from './style.mjs';
import { indexRules } from './match.mjs';
import { colorHex, themeVariables } from './styles-values.mjs';

function fromCss(css, count) {
  const diagnostics = [];
  const rules = compileRules(css, 'test.css', diagnostics);
  assert.deepEqual(
    diagnostics.filter((d) => d.layer !== 'render'),
    [],
  );
  if (count) assert.equal(rules.length, count);
  // Cross the same data-only boundary as a generated package.
  return indexRules(JSON.parse(JSON.stringify(rules)));
}

test('specificity, source order, !important, inline React styles, and inheritance', () => {
  const match = fromCss(`
    :root { color: #111; border: 0; font-size: 14px; }
    .x, .y { color: #222; width: 4px !important; }
    #a { color: #333; width: 22px; }
    div.x.y { color: #444; border: inherit; }
    .x.y { color: #555; }
    .y { gap: 4px; }
    .x { gap: 9px; }
    :where(#a) { gap: 12px; }
    :is(.x,#other) { height: 1px; }
    .y.x { height: 2px; }
    span { color: unset; font-size: initial; }
  `);
  const root = match('main');
  const div = match('div', 'x y', { id: 'a', style: { width: 20, flexGrow: 2, marginTop: 3 } }, root);
  assert.deepEqual(
    { ...div },
    {
      color: '#333',
      border: '0',
      'font-size': '14px',
      width: '4px',
      height: '1px',
      gap: '9px',
      'flex-grow': '2',
      'margin-top': '3px',
    },
  );
  assert.deepEqual({ ...match('span', '', {}, div) }, { color: '#333' });
  assert.equal(match('div', 'x y', { style: { color: 'red' } }, root).color, 'red');
  assert.equal(match('div', 'y x', {}, root).color, '#444');
  assert.equal(match('div', 'y x', {}, root).gap, '9px');
});

test('later shorthands override longhands in CSS, inline and priority order', () => {
  const match = fromCss(`
    .first { padding: 1px; padding-left: 4px; margin-top: 2px !important; background-color: red; }
    .second { padding: 5px; background: #fff; margin: 8px; }
  `);
  const both = match('div', 'first second', { style: { margin: 3 } });
  assert.deepEqual({ ...both }, { padding: '5px', background: '#fff', margin: '3px', 'margin-top': '2px' });
  assert.equal(match('div', 'first second', { style: { paddingLeft: 6 } })['padding-left'], '6px');
});

test('descendant backtracking, direct children and adjacent/general siblings', () => {
  const match = fromCss(`
    main > .nest button { color: #aaa; }
    .nest > .first + button:not([disabled]) { gap: 4px; }
    .first ~ button { height: 2px; }
    .first + button + span { display: flex; }
    .nest > .nest:only-child { padding: 5px; }
  `);
  const outer = match('div', 'nest', {}, match('main'));
  const nest = match('div', 'nest', {}, outer, { firstChild: true, lastChild: true });
  assert.equal(nest.padding, '5px');
  const first = match('div', 'first', {}, nest);
  const next = match('button', '', { disabled: false }, nest, { previousSibling: first });
  assert.deepEqual(
    { ...next },
    { 'font-family': '-webkit-small-control', color: '#aaa', gap: '4px', height: '2px' },
  );
  const span = match('span', '', {}, nest, { previousSibling: next });
  assert.equal(span.display, 'flex');
  const last = match('button', '', {}, nest, { previousSibling: span });
  assert.equal(last.gap, undefined);
  assert.equal(last.height, '2px');
  assert.equal(match('button', '', { disabled: true }, nest, { previousSibling: first }).gap, undefined);
});

test('attributes, focus and hover states, pseudo-element isolation', () => {
  const match = fromCss(`
    [class~=label][data-mode^="PRE" i][data-mode$="test"][aria-checked=false] { color: #fff; }
    [lang|=en][for*=word] { padding: 1px; }
    label:hover input:checked:focus-visible:enabled { width: 4px; }
    input:focus { height: 5px; }
    label:focus-within input:disabled { opacity: 0.6; }
    input { --hint: #aab; }
    input::placeholder { color: var(--hint); }
    input:active::after { content:"var(--unresolved)"; }
  `);
  const label = match(
    'label',
    'a label',
    { lang: 'en-US', htmlFor: 'password', 'aria-checked': false, 'data-mode': 'pre-test' },
    null,
    { hover: true, focusWithin: true },
  );
  assert.deepEqual({ ...label }, { color: '#fff', padding: '1px' });
  const input = match('input', '', { checked: true }, label, { focusVisible: true });
  assert.deepEqual({ ...input }, { color: '#fff', 'font-family': '-webkit-small-control', width: '4px', height: '5px' });
  assert.equal(match('input', '', { disabled: true }, label).opacity, '0.6');
  assert.equal(match('input', '', {}, label, { pseudo: 'placeholder' }).color, '#aab');
  assert.equal(
    match('input', '', {}, label, { pseudo: 'after', active: true }).content,
    '"var(--unresolved)"',
  );
});

test('variables inherit their computed value; cycle and size safeguards preserve fallbacks', () => {
  const chain = Array.from(
    { length: 20 },
    (_, i) => '--x' + (i + 1) + ':var(--x' + i + ') var(--x' + i + ');',
  ).join('');
  const match = fromCss(`
    .root { --x0: 1; ${chain} --a: var(--b,red); --b: var(--a); --c: var(--d); --d: 5px; }
    .child {
      --d: 7px;
      color: var(--a, var(--b, #fff)); width: var(--x20, 1px);
      margin: calc(var(--c) + var(--d)); padding: calc(var(--radius, 8px) - 2px);
      background: color-mix(in srgb,hsl(var(--primary)) 50%, transparent);
    }
  `);
  const root = match('div', 'root', {}, null, { variables: { '--primary': '120 100% 50%' } });
  const child = match('span', 'child', {}, root);
  assert.deepEqual(
    { ...child },
    { color: '#fff', width: '1px', margin: '12px', padding: '6px', background: '#00ff0080' },
  );
});

test('sRGB mixes account for alpha and unallocated weight', () => {
  assert.equal(colorHex('rgb(255 100% 0 / 25%)'), '#ffff0040');
  assert.equal(colorHex('hsl(-120deg,100%,50%)'), '#0000ff');
  assert.equal(colorHex('color-mix(in srgb, #f008, #0000)'), '#ff000044');
  assert.equal(colorHex('color-mix(in srgb, #000 25%, #fff 25%)'), '#80808080');
  assert.equal(colorHex('color-mix(in srgb, rgba(0,0,255,0.5), #fff)'), '#aaaaffbf');
  assert.equal(colorHex('color-mix(in srgb, #000 0%, #fff 0%)'), undefined);
  assert.equal(colorHex('bogus'), undefined);
  assert.equal(themeVariables({ accent: 'x', foreground: 'y' })['--primary'], 'x');
  assert.notEqual(themeVariables('light')['--foreground'], themeVariables('dark')['--foreground']);
});

test('media and container conditions use distinct sizes and cascade independently', () => {
  const match = fromCss(`
    @media (max-width: 760px) { main { width: 5px; } @container (min-height: 300px) { b { display: block; } } }
    @container (max-width: 400px) { b { padding: 4px; } }
  `);
  const main = match('main', '', {}, null, { viewportWidth: 760, containerHeight: 300, containerWidth: 400 });
  assert.equal(main.width, '5px');
  assert.deepEqual({ ...match('b', '', {}, main) }, { display: 'block', padding: '4px' });
  assert.deepEqual({ ...match('b', '', {}, main, { containerWidth: 401 }) }, { display: 'block' });
  assert.deepEqual({ ...match('b', '', {}, main, { viewportWidth: 761 }) }, { padding: '4px' });
  assert.deepEqual({ ...match('b') }, {});
});

test('unsupported selectors, conditions and rendering are separately visible', () => {
  const diagnostics = [];
  const rules = compileRules(
    '.a:has(b),.b{color:red; filter: brightness(50%)}\n@media print{.a{padding:0}}',
    'ui.css',
    diagnostics,
  );
  assert.equal(rules.length, 1);
  assert.equal(diagnostics.at(-1).feature, 'filter');
  assert.deepEqual(
    diagnostics.map((d) => [d.layer, d.line]),
    [
      ['selector', 1],
      ['condition', 2],
      ['render', 1],
    ],
  );
});

test('matching does not retain detached styles, callback props or child trees', async () => {
  if (!global.gc) {
    assert(!process.execArgv.includes('--expose-gc'));
    execFileSync(
      process.execPath,
      ['--expose-gc', '--test-name-pattern=^matching does not retain', import.meta.filename],
      { env: { ...process.env, NODE_TEST_CONTEXT: undefined }, timeout: 10000 },
    );
    return;
  }
  const match = fromCss(`
    div > b + span { color:var(--color); }
    [data-state] { display:flex; }
    span::-webkit-scrollbar-track { background:transparent }
    *::-webkit-scrollbar-thumb { background-color:var(--color) }
    *::-webkit-scrollbar-thumb:hover { background-color:#fff }
  `);
  const refs = [];
  let retained;
  function cycle(index) {
    const attrs = { 'data-state': 'on', onClick() {}, children: { index }, style: { '--color': '#aaa' } };
    const root = match('div', '', attrs);
    const first = match('b', '', attrs, root);
    const child = match('span', '', {}, root, { previousSibling: first });
    const { track, thumb, hover } = match.scrollbarParts(child);
    assert.equal(thumb['background-color'], '#aaa');
    assert.equal(hover['background-color'], '#fff');
    refs.push(new WeakRef(track), new WeakRef(thumb), new WeakRef(hover));
    refs.push(new WeakRef(root), new WeakRef(first), new WeakRef(attrs.children), new WeakRef(attrs.onClick));
    if (index % 100 === 0) retained = child;
    else refs.push(new WeakRef(child));
  }
  for (let i = 0; i < 1000; i++) cycle(i);
  await setImmediate();
  global.gc();
  await setImmediate();
  global.gc();
  assert.equal(retained.color, '#aaa');
  assert.equal(refs.filter((ref) => ref.deref() !== undefined).length, 0);
  assert.equal(typeof match, 'function');
});

// Optional integration gate for a local checkout containing the pinned V1 repositories.
for (const [name, commit, count] of [
  ['monitor', 'd2fa46fc8c50318e1898b60d85cb168e7276d01b', 189],
  ['database', 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad', 650],
]) {
  test('V1 ' + name + ' accepts all ' + count + ' selector branches and resolves the view theme', (t) => {
    const repo = resolve(import.meta.dirname, '../../../../../netcatty-' + name + '-plugin');
    const snapshot = spawnSync('git', ['-C', repo, 'show', commit + ':src/style.css'], { encoding: 'utf8' });
    if (snapshot.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
    const match = fromCss(snapshot.stdout, count);
    for (const theme of ['dark', 'light']) {
      const variables = themeVariables(theme);
      assert.equal(variables['--primary-foreground'], '0 0% 0%');
      if (theme === 'dark') variables['--radius'] = '0.5rem';
      const root = match('div', name === 'monitor' ? 'nm-root' : 'ndb-workbench', {}, null, {
        variables,
        viewportWidth: 1024,
      });
      assert.equal(root.color, 'hsl(' + variables['--foreground'] + ')');
      if (name === 'monitor') {
        const split = match('div', 'nm-split', {}, root);
        const props = { 'data-split-handle': '', style: { width: 7 } };
        assert.equal(match('div', '', props, split).width, '1px');
        assert.equal(match('div', '', props, split, { pseudo: 'after' }).inset, '0 -3px');
        assert.match(match('div', 'nm-toolbar', {}, root)['border-bottom'], /^1px solid #[a-f\d]{6}61$/);
      } else {
        const welcome = match('div', 'ndb-welcome', {}, root);
        assert.equal(match('div', 'ndb-quick-card', {}, welcome)['border-radius'], '6px');
        assert.equal(
          match('div', 'ndb-quick-actions', {}, welcome, { containerWidth: 780 })['grid-template-columns'],
          '1fr',
        );
        assert.equal(
          match('div', 'ndb-quick-actions', {}, welcome, { viewportWidth: 580 })['grid-template-columns'],
          '1fr',
        );
        assert.match(match('div', 'ndb-quick-actions', {}, welcome)['grid-template-columns'], /^repeat\(2,/);
      }
    }
  });
}
