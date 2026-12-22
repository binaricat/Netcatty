import assert from 'node:assert/strict';
import { test } from 'node:test';
import { jsx, registerHostReactView } from './runtime.mjs';
import { compileRules } from './style.mjs';

function form(t, content, style) {
  let receive, root;
  const views = {
    onDidReceiveMessage(_, fn) {
      receive = fn;
      return {
        dispose() {
          receive = null;
        },
      };
    },
    postMessage(_, { ops }) {
      root ??= ops[0].node;
    },
  };
  const css = `
    form {display:flex; flex-wrap:wrap; gap:6px}
    label {display:flex; flex-direction:column}
    input { border:1px solid #888; padding:0 9px; font-size:12px; height:28px }
    .mono {font-family:monospace}
  `;
  const handle = registerHostReactView(
    views,
    'fields',
    () => jsx('form', { children: content, style }),
    compileRules(css, 'fields.css'),
  );
  t.after(() => handle.dispose());
  receive({ kind: 'host-ui.open', instanceId: 'example' });
  return root.children.map((group) => group.children.at(-1).props.layout);
}

function field(key, attrs = {}, style) {
  return jsx(
    'label',
    { style, children: [jsx('span', { children: 'Label' }, 'caption'), jsx('input', attrs, 'control')] },
    key,
  );
}

test('a wrapping row accounts for a plain text field before allocating space to flexible siblings', (t) => {
  const [name, target, fixed] = form(t, [
    field('name', { placeholder: 'Short' }, { minWidth: 140 }),
    field('target', { placeholder: 'Name'.repeat(20) }, { minWidth: 200, flex: 1 }),
    field('port', { type: 'number' }, { width: 110 }),
  ]);
  assert.equal(name.width, 145);
  assert.equal(name.maxWidth, '100%');
  assert.equal(target.width, undefined);
  assert.equal(fixed.width, undefined);
});

test('the 2x default control face matches Electron intrinsic widths across sizes and edge widths', (t) => {
  const values = [
    [10, 124],
    [11, 134.5],
    [12, 145],
    [12.5, 155],
    [13, 155.5],
    [14, 165.5],
    [16, 186.5],
  ];
  const inputs = values.map(([fontSize]) => field(fontSize, { style: { fontSize } }));
  const sizes = form(t, [
    ...inputs,
    field('small', { size: '5' }),
    field('short', { size: 1 }),
    field('reset', { size: 0 }),
    field('sides', { size: 10, style: { paddingLeft: 1, paddingRight: 3, border: '2px solid #bbb' } }),
  ]);
  assert.deepEqual(
    sizes.map((l) => l.width),
    [...values.map((v) => v[1]), 55, 31, 145, 73],
  );
});

test('authored field widths, different control faces and fixed or flexible columns keep their own sizing', (t) => {
  const layouts = form(t, [
    field('fixed', { style: { width: 102 } }),
    field('pct', { style: { width: '100%' } }),
    field('mono', { className: 'mono' }),
    field('column', {}, { width: 220 }),
    field('grow', {}, { flexGrow: 1 }),
    field('number', { type: 'number' }),
    field('row', {}, { flexDirection: 'row' }),
    field('hidden', { style: { position: 'absolute' } }),
    field('min', {}, { minWidth: 210 }),
  ]);
  assert.deepEqual(
    layouts.map((l) => l.width),
    [102, '100%', undefined, undefined, undefined, undefined, undefined, undefined, undefined],
  );
});

test('the preferred width is bounded and isolated to wrapped rows', (t) => {
  for (const style of [{ flexWrap: 'nowrap' }, { flexDirection: 'column' }, { display: 'block' }]) {
    assert.equal(form(t, [field('word')], style)[0].width, undefined);
  }
  const [limit, huge, constrained] = form(t, [
    field('limit', { style: { maxWidth: 95 } }),
    field('huge', { size: 9999999 }),
    field('constrained', { size: 10 }, { minWidth: 140 }),
  ]);
  assert.equal(limit.maxWidth, 95);
  assert.equal(huge.width, 65536);
  assert.equal(constrained.width, undefined);
});

test('horizontal flex groups retain definite field contributions without overriding author sizing', (t) => {
  let receive, root;
  const views = {
    onDidReceiveMessage(_, fn) {
      receive = fn;
      return { dispose() { receive = null; } };
    },
    postMessage(_, { ops }) { root ??= ops[0].node; },
  };
  const group = (key, style, input, hidden = false) =>
    jsx('div', {
      style, children: [
        jsx('span', { style: { position: 'absolute', width: 14 } }, 'icon'),
        jsx('input', { type: 'text', hidden, style: input }, 'field'),
      ],
    }, key);
  const content = [
    group('fixed', {}, { width: 164 }),
    group('zero', { minWidth: 0 }, { width: 164 }),
    group('bounded', { maxWidth: 90 }, { width: 164 }),
    group('fluid', {}, { width: '100%' }),
    group('clipped', { overflow: 'hidden' }, { width: 120 }),
    group('positioned', {}, { position: 'absolute', width: 80 }),
    group('hidden', {}, { width: 90 }, true),
    group('margins', {}, { width: 100, marginLeft: 5, maxWidth: 70 }),
    group('explicit', { width: 100 }, { width: 164 }),
    group('large', {}, { width: 65536 }),
  ];
  const rules = compileRules('section,div{display:flex} div{padding:0 4px;border:1px solid #aaa}', 'groups.css');
  const handle = registerHostReactView(views, 'fields', () => jsx('section', { children: content }), rules);
  t.after(() => handle.dispose());
  receive({ kind: 'host-ui.open', instanceId: 'form' });
  assert.deepEqual(root.children.map(n => n.props.layout.minWidth),
    [174, 0, 90, undefined, undefined, undefined, undefined, 85, undefined, 65536]);
});
