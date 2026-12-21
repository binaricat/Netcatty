import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import Ajv from 'ajv/dist/2020.js';
import { Fragment, jsx, registerHostReactView } from './runtime.mjs';
import { tableFlow } from './table-flow.mjs';
import { compileRules } from './style.mjs';

const contract = new URL('../../../plugin-contract/schema/plugin-contract.schema.json', import.meta.url);
const valid = new Ajv().compile(JSON.parse(readFileSync(contract, 'utf8')).$defs.LayoutProps);
let nextKey = 0;
const el = (tag, children, attrs, key = ++nextKey) => jsx(tag, { ...attrs, children }, key);
const widths = (row) => row.children.map((cell) => cell.props.layout.width);

function inspect(node) {
  const layout = node.props?.layout;
  if (layout) assert.ok(valid(layout), JSON.stringify({ layout, errors: valid.errors }));
  for (const child of node.children ?? []) inspect(child);
}

function render(t, children, attrs, css = '') {
  let open, root;
  const registration = registerHostReactView(
    {
      onDidReceiveMessage(_, fn) {
        open = fn;
        return { dispose() { open = null; } };
      },
      postMessage(_, message) {
        root ??= message.ops[0]?.node;
      },
    },
    'fixture',
    () => el('table', children, attrs),
    compileRules(css, 'fixture.css'),
  );
  t.after(() => registration.dispose());
  open({ kind: 'host-ui.open', instanceId: 'sample' });
  inspect(root);
  return root;
}

test('direct JSX groups share fixed and flexible tracks without replacing source controls', (t) => {
  const data = ['key', 'description'];
  const pane = render(t, [
    el('thead', el('tr', [
      el('th', null, { style: { width: 32 } }),
      el('th', 'State', { width: '96px' }),
      ...data.map((text) => el('th', text, {}, text)),
    ])),
    el('tbody', [
      el('tr', [
        el('td', el('input', null, { type: 'checkbox', checked: true, onChange() {} })),
        el('td', el('strong', 'ok')),
        el('td', 12),
        el('td', 'description', { onClick() {} }),
      ]),
      el('tr', el('td', 'No rows', { colSpan: 4, style: { textAlign: 'center' } })),
    ]),
  ], {}, 'table th, table td { padding: 7px 12px; border-bottom: 1px solid #ddd }');
  const [head, body] = pane.children;
  const [title] = head.children;
  const [row, empty] = body.children;
  for (const node of [pane, head, body]) assert.equal(node.props.direction, 'col');
  for (const node of [title, row, empty]) {
    assert.equal(node.props.direction, 'row');
    assert.equal(node.props.align, 'stretch');
  }
  assert.deepEqual(widths(title), [32, 96, 0, 0]);
  assert.deepEqual(widths(title), widths(row));
  assert.equal(row.children[2].props.layout.flexGrow, row.children[3].props.layout.flexGrow);
  assert.ok(row.children[2].props.layout.flexGrow > 0);
  assert.equal(row.children[0].children[0].kind, 'Checkbox');
  assert.ok(row.children[3].events.includes('click'));
  assert.equal(title.children[1].props.layout.pl, 12);
  assert.equal(row.children[1].props.layout.border, 'bottom');
  assert.deepEqual(widths(empty), ['100%']);
  assert.equal(empty.children[0].props.textAlign, 'center');
});

test('conditional columns, keyed rows, fragments and partial spans conserve rounded edges', (t) => {
  const rows = render(t, [
    el('tr', [el('td', 'A'), false, el(Fragment, [el('td', 'B'), el('td', 'C')])], {}, 'first'),
    el('tr', [el('td', 'AB', { colSpan: '2' }), el('td', 'C')], {}, 'second'),
    el('tr', el('td', 'all', { colSpan: 3 }), {}, 'third'),
  ]).children;
  assert.deepEqual(widths(rows[0]), ['33.333%', '33.334%', '33.333%']);
  assert.deepEqual(widths(rows[1]), ['66.667%', '33.333%']);
  assert.deepEqual(widths(rows[2]), ['100%']);
});

test('mixed partial span reserves its fixed prefix and grows by exactly one auto share', (t) => {
  const rows = render(t, [
    el('tr', [el('td', 'A', { width: 48 }), el('td', 'B'), el('td', 'C')]),
    el('tr', [el('td', 'AB', { colSpan: 2 }), el('td', 'C')]),
  ]).children;
  assert.deepEqual(widths(rows[1]), [48, 0]);
  assert.equal(rows[1].children[0].props.layout.flexGrow, rows[0].children[1].props.layout.flexGrow);
});

test('percent and pixel widths share constraints from later body cells; nested tables are independent', (t) => {
  const inner = el('table', el('tr', [el('td', 1), el('td', 2)]));
  const [first, second] = render(t, [
    el('tr', [el('th', 'item'), el('th', 'quantity'), el('th', 'total')]),
    el('tr', [
      el('td', inner, { style: { width: 40 } }),
      el('td', 4, { style: { width: '25%', minWidth: 30 } }),
      el('td', 42, { style: { maxWidth: 280 } }),
    ]),
  ], { style: { width: 440 } }).children;
  assert.deepEqual(widths(first), [40, 110, 290]);
  assert.deepEqual(widths(first), widths(second));
  assert.equal(first.children[1].props.layout.minWidth, 30);
  assert.equal(first.children[2].props.layout.maxWidth, 280);
  assert.deepEqual(widths(second.children[0].children[0].children[0]), ['50%', '50%']);
});

test('invalid, very wide and fractional dimensions stay inside the current protocol', (t) => {
  const rows = render(t, [
    el('tr', [
      el('td', 'a', { width: '10.123456%', colSpan: -1 }),
      el('td', 'b', { width: '99.99%', colSpan: Number.NaN }),
      el('td', 'c', { width: Infinity, colSpan: 0 }),
    ]),
    el('tr', el('td', 'all', { colSpan: 3 })),
  ]).children;
  assert.equal(widths(rows[0]).reduce((sum, width) => sum + parseFloat(width), 0), 100);
  const [large, span] = render(t, [
    el('tr', [el('td', 'a', { width: 65536 }), el('td', 'b', { width: 65536 })]),
    el('tr', el('td', 'both', { colSpan: 2 })),
  ]).children;
  assert.deepEqual(widths(large), [65536, 65536]);
  assert.deepEqual(widths(span), [65536]);
});

test('column and node limits fail explicitly without expanding huge spans into new controls', () => {
  const item = el('td', 'cell', { colSpan: Number.MAX_SAFE_INTEGER });
  const one = tableFlow('table', el('tr', item), {});
  assert.equal(one.children[0].props.attrs.children.length, 1);
  assert.throws(() => tableFlow('table', el('tr', [item, item]), {}), /column limit/);
  const row = el('tr', Array(4).fill(el('td', 'value')));
  assert.throws(() => tableFlow('table', Array(500).fill(row), {}), /node limit/);
});

test('reusing JSX in independently sized tables leaves the input unchanged', () => {
  const cell = el('td', 'value', {}, 'stable');
  for (let i = 1; i <= 100; i++) {
    const head = el('tr', el('th', 'column', { width: i }));
    const plan = tableFlow('table', [head, el('tr', cell)], {});
    const projected = plan.children[1].props.attrs.children[0];
    assert.equal(projected.props.tableTrack.width, i);
    assert.equal(projected.props.attrs, cell.props.attrs);
    assert.equal(cell.props.tableTrack, undefined);
  }
});

test('discarded tables release cell closures after repeated workbench mounts', async () => {
  if (!globalThis.gc) {
    execFileSync(
      process.execPath,
      ['--expose-gc', '--test-name-pattern=^discarded tables', import.meta.filename],
      { env: { ...process.env, NODE_TEST_CONTEXT: undefined }, timeout: 10000 },
    );
    return;
  }
  const refs = [];
  let receive;
  const registration = registerHostReactView(
    {
      onDidReceiveMessage(_, fn) {
        receive = fn;
        return { dispose() { receive = null; } };
      },
      postMessage() {},
    },
    'release',
    () => {
      const target = {};
      refs.push(new WeakRef(target));
      return el('table', el('tbody', el('tr', el('td', 'value', { onClick: () => target }))));
    },
  );
  try {
    for (let i = 0; i < 100; i++) {
      receive({ kind: 'host-ui.open', instanceId: 'repeat' });
      receive({ kind: 'host-ui.close', instanceId: 'repeat' });
    }
  } finally {
    registration.dispose();
  }
  for (let i = 0; i < 3; i++) {
    await new Promise((resolve) => setImmediate(resolve));
    globalThis.gc();
  }
  assert.equal(refs.length, 100);
  assert.equal(refs.filter((ref) => ref.deref()).length, 0);
});

test('separate borders reserve outside and inter-cell gaps exactly once across sections and spans', (t) => {
  const diagnostics = [];
  const css = 'table { border-collapse:separate; border-spacing:4px 7px; padding:2px; border:1px solid #eee }';
  compileRules(css, 'test.css', diagnostics);
  assert.deepEqual(diagnostics, []);
  const table = render(t, [
    el('thead', el('tr', [el('th', 'A'), el('th', 'B'), el('th', 'C')])),
    el('tbody', [el('tr', [el('td', 'pair', { colSpan: 2 }), el('td', 'single')]),
      el('tr', el('td', 'all', { colSpan: 3 }))]),
  ], {style: {width: 322}}, css);
  const [head, body] = table.children;
  assert.equal(table.props.layout.pl, 6);
  assert.equal(table.props.layout.pb, 9);
  assert.equal(table.props.gap, 7);
  assert.equal(body.props.gap, 7);
  assert.equal(head.children[0].props.gap, 4);
  assert.deepEqual(widths(head.children[0]), [100, 100, 100]);
  assert.deepEqual(widths(body.children[0]), [204, 100]);
  assert.deepEqual(widths(body.children[1]), [308]);
});

test('fluid tracks divide residual space and collapsed borders remain a diagnostic', (t) => {
  const [first, span] = render(t, [
    el('tr', [el('td', 'a'), el('td', 'b')]), el('tr', el('td', 'all', { colSpan: 2 })),
  ], {style: {borderSpacing: '6px'}}).children;
  assert.deepEqual(widths(first), [0, 0]);
  assert.equal(first.children[0].props.layout.flexGrow, first.children[1].props.layout.flexGrow);
  assert.deepEqual(widths(span), [6]);
  assert.equal(span.children[0].props.layout.flexGrow, 10000);
  const diagnostics = [];
  for (const rule of ['border-collapse:collapse', 'border-spacing:-1px', 'border-spacing:1px 2px 3px',
    'border-spacing:0 2%', 'border-spacing:65537px']) {
    compileRules('table {' + rule + '}', 'test.css', diagnostics);
  }
  assert.equal(diagnostics.length, 5);
});
