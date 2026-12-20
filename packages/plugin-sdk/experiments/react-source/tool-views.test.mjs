import test from 'node:test';
import assert from 'node:assert/strict';
import { toolView, withToolViews } from './tool-views.mjs';

const sql = 'SELECT 1';
const pin = {
  toolName: 'db_pin_chart_to_dashboard',
  args: { title: 'Sales', sql, connectionId: 'one' },
  label: 'Pin',
};
const definitions = [
  {
    name: pin.toolName,
    inputSchema: {
      type: 'object',
      required: ['title', 'sql'],
      properties: { title: { type: 'string' }, sql: { type: 'string' }, connectionId: { type: 'string' } },
      additionalProperties: false,
    },
  },
];
const card = {
  kind: 'bi-chart',
  sql,
  title: 'Sales',
  pinAction: pin,
  chartSpec: { type: 'bar', categories: ['East', 'West'], series: [{ name: 'Total', data: [80, 40] }] },
};

test('legacy artifacts become ordinary passive nodes without mutating results', () => {
  const v = toolView(card, 'dark', definitions);
  assert.equal(v.kind, 'view');
  assert.deepEqual(v.actions, [pin]);
  assert.ok(JSON.stringify(v).includes('East'));
  assert.ok(JSON.stringify(v).includes('drawing'));
  function check(n) {
    assert.ok(['Stack', 'Text', 'text'].includes(n.kind));
    assert.equal(n.events, undefined);
    n.children?.forEach(check);
  }
  check(v.content);
  assert.equal(card.kind, 'bi-chart');
  assert.equal(toolView({ ...card, sql: 'SELECT 2' }, 'dark', definitions).actions.length, 0);
  assert.equal(
    toolView({ ...card, pinAction: { ...pin, toolName: 'other' } }, 'dark', definitions).actions.length,
    0,
  );
  assert.deepEqual(toolView(card, 'dark').actions, []);
});

test('results remain scoped to the original tool registration and context', async () => {
  const opts = { viewId: 'example.view' },
    def = [{ name: 'lookup' }],
    dispose = { dispose() {} };
  let invoke;
  const ai = Object.freeze({
    registerTools(tools, handler, options) {
      assert.equal(tools, def);
      assert.equal(options, opts);
      invoke = handler;
      return dispose;
    },
  });
  const base = Object.freeze({ ai, views: {} });
  const wrapped = withToolViews(base);
  assert.equal(wrapped.views, base.views);
  assert.equal(
    wrapped.ai.registerTools(
      def,
      async (name, args, meta) => {
        assert.equal(meta, opts);
        return name === 'lookup' ? args : { _netcattyArtifact: card };
      },
      opts,
    ),
    dispose,
  );
  const result = { rows: [] };
  assert.equal(await invoke('lookup', result, opts), result);
  assert.equal((await invoke('chart', {}, opts))._netcattyArtifact.kind, 'view');
  assert.equal(withToolViews(result), result);
});

test('other authors can supply their own views, with no database fields', () => {
  const view = { kind: 'view', content: { id: 't', kind: 'text', text: 'Balance' }, actions: [] };
  assert.equal(toolView(view), view);
  const result = toolView({ kind: 'sql-result', columns: ['key'], rows: [['中文']], sql });
  assert.ok(JSON.stringify(result.content).includes('中文'));
});

test('a third-party author chooses the tools, labels and arguments for each slot', () => {
  const viewId = 'sample.inventory';
  const inputSchema = {
    type: 'object',
    properties: { key: { type: 'integer' } },
    required: ['key'],
    additionalProperties: false,
  };
  const tools = ['save-Item', 'open', 'graph'].map((name) => ({ name, inputSchema, viewId }));
  const pinAction = { toolName: 'save-Item', args: { key: 1 }, label: 'Save' };
  const openAction = { toolName: 'open', args: { key: 1 }, label: 'Open' };
  const chartAction = { toolName: 'graph', args: { key: 1 }, label: 'Graph' };
  const chart = { kind: 'bi-chart', chartSpec: card.chartSpec, pinAction, openAction };
  const table = { kind: 'sql-result', columns: ['Count'], rows: [[3]], chartAction, openAction };
  const convert = (card) => toolView(card, 'dark', tools, viewId).actions;
  assert.deepEqual(convert(chart), [pinAction, openAction]);
  assert.deepEqual(convert(table), [chartAction, openAction]);
  assert.deepEqual(convert({ ...chart, openAction: undefined }), [pinAction]);
  assert.deepEqual(toolView(chart, 'dark', tools, 'sample.other').actions, []);
  const view = { kind: 'view', content: { id: 'root', kind: 'Stack' }, actions: [pinAction] };
  assert.deepEqual(convert(view), [pinAction]);
  for (const args of [null, [], {}, { key: '1' }, { key: 1.5 }, { key: 1, extra: 2 }]) {
    assert.deepEqual(convert({ ...chart, pinAction: { ...pinAction, args } }), [openAction]);
  }
});

test('registration scopes and later changes cannot authorize a different action', async () => {
  let handler;
  const context = withToolViews({
    ai: {
      registerTools(_tools, execute) {
        handler = execute;
      },
    },
  });
  const tools = [
    { name: 'lookup', inputSchema: {} },
    { name: 'next', inputSchema: {} },
  ];
  const options = { viewId: 'sample.one' };
  context.ai.registerTools(tools, (_name, artifact) => ({ _netcattyArtifact: artifact }), options);
  const run = async (toolName, viewId) => {
    const openAction = { toolName, args: {} };
    const result = await handler('lookup', { kind: 'bi-chart', openAction }, { viewId });
    return result._netcattyArtifact.actions;
  };
  tools[1].name = 'changed';
  options.viewId = 'sample.two';
  assert.deepEqual(await run('next', 'sample.one'), [{ toolName: 'next', args: {}, label: 'next' }]);
  assert.deepEqual(await run('changed', 'sample.one'), []);
  assert.deepEqual(await run('next', 'sample.two'), []);
});

test('table preview uses aligned columns, reports clipping and keeps optional details separate', () => {
  const data = {
    kind: 'sql-result',
    sql: 'select ' + 'x'.repeat(3000),
    rowCount: 12,
    totalRows: 42,
    durationMs: 4,
    truncated: true,
    columns: ['City', 'Rain', 'c', 'd', 'e', 'f', 'g', 'h', 'invisible'],
    rows: Array.from({ length: 12 }, (_, i) => ['City' + i, i === 0 ? null : i, true, { n: i }]),
  };
  const result = toolView(data);
  const table = result.content.children.find((c) => c.kind === 'Stack');
  assert.equal(table.children.length, 11);
  const widths = table.children[0].children.map((cell) => cell.props.layout.width);
  for (const row of table.children)
    assert.deepEqual(
      row.children.map((c) => c.props.layout.width),
      widths,
    );
  const body = JSON.stringify(result.content);
  for (const value of ['+1', 'NULL', 'City9', '12 rows · 4ms', 'Showing 10 of 42 rows (capped)'])
    assert.ok(body.includes(value));
  for (const value of ['invisible', 'City10', data.sql]) assert.ok(!body.includes(value));
  assert.equal(result.details.content.children[0].text, data.sql);
  assert.equal(toolView(card).details.label, 'SQL');
  assert.ok(JSON.stringify(toolView({ ...data, rows: [], rowCount: 0 })).includes('Query returned 0 rows.'));
});
