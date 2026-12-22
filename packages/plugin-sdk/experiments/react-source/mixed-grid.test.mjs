import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { test } from 'node:test';
import { useState } from 'react';
import { mixedColumns, mixedGrid } from './mixed-grid.mjs';
import { jsx, registerHostReactView } from './runtime.mjs';
import { compileRules } from './style.mjs';

function render(t, rules, node) {
  let open, root;
  const views = {
    onDidReceiveMessage(_, fn) {
      open = fn;
      return {
        dispose() {
          open = null;
        },
      };
    },
    postMessage(_, msg) {
      root ??= msg.ops[0].node;
    },
  };
  const registration = registerHostReactView(
    views,
    'fixture',
    () => node,
    compileRules(rules, 'fixture.css'),
  );
  t.after(() => registration.dispose());
  open({ kind: 'host-ui.open', instanceId: 'demo' });
  return root;
}

test('an appointment calendar keeps day gutters separate from the gaps between weeks', (t) => {
  const page = render(
    t,
    '.month {display:grid; grid-template-columns:repeat(7,1fr); gap:14px 3px}',
    jsx('section', {
      className: 'month',
      children: Array.from({ length: 31 }, (_, i) => jsx('div', { children: i + 1 }, i)),
    }),
  );
  assert.equal(page.kind, 'Grid');
  assert.equal(page.props.columns, 7);
  assert.equal(page.props.gap, 3);
  assert.equal(page.props.rowGap, 14);
  assert.equal(page.children.length, 31);
});

test('a responsive album can use flush rows and spaced columns without changing its minimum track width', (t) => {
  const page = render(
    t,
    '.album {display:grid; grid-template-columns:repeat(auto-fit,minmax(150px,1fr)); gap:12px; row-gap:0}',
    jsx('section', {
      className: 'album',
      children: ['A', 'B', 'C'].map((id) => jsx('div', { children: id }, id)),
    }),
  );
  assert.equal(page.kind, 'Grid');
  assert.equal(page.props.minColumnWidth, 150);
  assert.equal(page.props.collapseEmpty, true);
  assert.equal(page.props.gap, 12);
  assert.equal(page.props.rowGap, 0);
});

test('Monitor V1 uses separate metadata gaps and a single fixed-flex-fixed wall row', (t) => {
  const repo = resolve(import.meta.dirname, '../../../../../netcatty-monitor-plugin');
  const css = spawnSync(
    'git',
    ['-C', repo, 'show', 'd2fa46fc8c50318e1898b60d85cb168e7276d01b:src/style.css'],
    { encoding: 'utf8' },
  );
  if (css.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
  const warnings = [];
  compileRules(css.stdout, 'style.css', warnings);
  assert.deepEqual(
    warnings
      .filter((w) => ['height', 'gap', 'grid-template-columns', 'max-height'].includes(w.feature))
      .map((w) => [w.line, w.feature]),
    [],
  );
  const page = render(
    t,
    css.stdout,
    jsx('div', {
      className: 'nm-root',
      children: [
        jsx(
          'div',
          {
            className: 'nm-meta-grid',
            children: [1, 2, 3, 4, 5].map((n) => jsx('div', { className: 'nm-meta-item', children: n }, n)),
          },
          'meta',
        ),
        jsx(
          'div',
          {
            className: 'nm-wall-metric-row',
            children: [
              jsx('span', { children: 'CPU' }, 'label'),
              jsx('div', { className: 'nm-bar-track' }, 'bar'),
              jsx('span', { children: '23%' }, 'percent'),
            ],
          },
          'row',
        ),
      ],
    }),
  );
  const [meta, row] = page.children;
  assert.equal(meta.kind, 'Grid');
  assert.equal(meta.props.columns, 2);
  assert.equal(meta.props.gap, 12);
  assert.equal(meta.props.rowGap, 8);
  assert.equal(row.kind, 'Stack');
  assert.equal(row.props.direction, 'row');
  assert.equal(row.props.align, 'center');
  assert.equal(row.props.gap, 6);
  assert.deepEqual(
    row.children.map((c) => c.props.layout),
    [
      { width: 34, flexShrink: 0 },
      { flex: 1, minWidth: 0 },
      { width: 34, flexShrink: 0 },
    ],
  );
});

test('two-column address labels split free space 2:1 without depending on the host width', (t) => {
  const pane = render(
    t,
    '.address {display:grid;grid-template-columns:minmax(0,2fr) minmax(0, 1fr);gap:10px}',
    jsx('div', {
      className: 'address',
      children: [
        jsx('label', { children: 'Town' }, 'town'),
        jsx('label', { children: 'Postal code' }, 'zip'),
      ],
    }),
  );
  assert.equal(pane.kind, 'Stack');
  assert.equal(pane.props.direction, 'row');
  assert.equal(pane.props.gap, 10);
  assert.deepEqual(
    pane.children.map((x) => x.props.layout),
    [
      { flex: 2, minWidth: 0 },
      { flex: 1, minWidth: 0 },
    ],
  );
  assert.deepEqual(
    pane.children.map((x) => x.children[0].children[0].text),
    ['Town', 'Postal code'],
  );
});

test('music player preserves two fixed end controls and distributes the rest to the timeline', (t) => {
  const row = render(
    t,
    '.transport {display:grid;grid-template-columns:34px 1fr 34px;align-items:center;}',
    jsx('div', {
      className: 'transport',
      children: ['Prev', 'Track', 'Next'].map((children) => jsx('button', { children }, children)),
    }),
  );
  assert.equal(row.props.align, 'center');
  assert.deepEqual(
    row.children.map((x) => x.props.layout),
    [
      { width: 34, flexShrink: 0 },
      { flex: 1, minWidth: 0 },
      { width: 34, flexShrink: 0 },
    ],
  );
  assert.deepEqual(
    mixedColumns('minmax(0, 1.3fr) minmax(0, 1.2fr) auto auto 28px').map((x) => x.flex ?? x.width ?? 'auto'),
    [1.3, 1.2, 'auto', 'auto', 28],
  );
});
test('keeps repeated, unbounded and invalid track definitions off the mixed track path', () => {
  for (const raw of [
    'repeat(3,1fr)',
    '1fr 1fr',
    '0fr 1fr',
    '1fr 65537px',
    '1fr -3px',
    'auto 20vw',
    '1fr '.repeat(64) + 'auto',
    '1fr ' + ' '.repeat(2048) + '3fr',
    14,
    null,
  ])
    assert.equal(mixedColumns(raw), undefined);
});

test('a shopping list keeps alignment, independent gutters and a vacant last price track', (t) => {
  const list = render(
    t,
    '.tiles {display:grid;grid-template-columns:2fr 1fr; gap:0 12px; align-items:end}',
    jsx('section', {
      className: 'tiles',
      children: ['Pepper', '2.00', 'Honey'].map((v) => jsx('div', { children: v }, v)),
    }),
  );
  assert.equal(list.kind, 'Stack');
  assert.equal(list.props.direction, 'col');
  assert.equal(list.props.gap, 0);
  assert.equal(list.children.length, 2);
  for (const row of list.children) {
    assert.equal(row.props.direction, 'row');
    assert.equal(row.props.align, 'end');
    assert.equal(row.props.gap, 12);
    assert.deepEqual(
      row.children.map((cell) => cell.props.layout.flex),
      [2, 1],
    );
  }
  assert.deepEqual(
    list.children.flatMap((row) => row.children.map((cell) => cell.children[0]?.children[0].text)),
    ['Pepper', '2.00', 'Honey', undefined],
  );
  assert.deepEqual(list.children.at(-1).children.at(-1).events, []);
});

test('an agenda skips removed cells, layers absolute badges and preserves direct child styling', (t) => {
  const panel = render(
    t,
    `
    section { display:grid; grid-template-columns:40px 1fr 20px; align-items:baseline; row-gap:7px }
    section > span + span { color:#ff0000; }
    .off { display:none }
    .badge { position:absolute; z-index:2 }
    .back { position:absolute; z-index:-2 }
  `,
    jsx('section', {
      children: [
        jsx('span', { children: 'Mon' }, 'd1'),
        jsx('span', { className: 'badge', children: 'Latest' }, 'front'),
        jsx('span', { children: 'Meet' }, 'a'),
        jsx('span', { className: 'off', children: 'Canceled' }, 'b'),
        jsx('span', { children: '9' }, 'time'),
        jsx('span', { className: 'back', children: 'Background' }, 'back'),
        jsx('span', { hidden: true, children: 'Removed' }, 'c'),
        jsx('span', { children: 'Tue' }, 'd2'),
      ],
    }),
  );
  const [back, first, last, front] = panel.children;
  assert.equal(panel.props.gap, 7);
  assert.equal(back.children[0].text, 'Background');
  assert.equal(front.children[0].text, 'Latest');
  assert.equal(first.props.align, 'baseline');
  assert.equal(first.children[1].children[0].props.colorRgba, 0xff0000ff);
  assert.deepEqual(
    first.children.map((c) => c.children[0].children[0].text),
    ['Mon', 'Meet', '9'],
  );
  assert.equal(last.children[0].children[0].children[0].text, 'Tue');
  assert.deepEqual(
    last.children.map((c) => c.props.layout.width ?? c.props.layout.flex),
    [40, 1, 20],
  );
});

test('planning is linear, source keys follow reordered cells, and impossible surfaces fail before expansion', () => {
  const style = { 'grid-template-columns': '20px 2fr 1fr' };
  const items = Array.from({ length: 1755 }, (_, i) => ({ key: 'k' + i }));
  let emitted = 0;
  const wrap = (props, children) => {
    emitted++;
    return { props, children };
  };
  const plan = mixedGrid(style, {}, items, wrap);
  assert.equal(plan.content.length, 585);
  assert.equal(emitted, 585 + 1755);
  assert.deepEqual(
    plan.content.flatMap((row) => row.children.map((c) => c.props.key)),
    items.map((i) => i.key),
  );
  const reversed = mixedGrid(style, {}, items.slice(0, 4).reverse(), wrap);
  assert.deepEqual(
    reversed.content.map((r) => r.children.map((c) => c.props.key)),
    [
      ['k3', 'k2', 'k1'],
      ['k0', 'empty:1', 'empty:2'],
    ],
  );
  assert.equal(reversed.content[0].children[0].children, items[3]);
  emitted = 0;
  assert.throws(() => mixedGrid(style, {}, [...items, { key: 'one more' }], wrap), /node limit/);
  assert.equal(emitted, 0);
  assert.equal(mixedGrid(style, {}, [], wrap), undefined);
  assert.equal(mixedColumns('50px' + ' 1fr'.repeat(63)).length, 64);
  for (const columns of ['repeat(65,1fr)', 'repeat(0,1fr)', '1fr '.repeat(65), '20px' + ' 1fr'.repeat(64)]) {
    const warnings = [];
    compileRules('.wide {display:grid; grid-template-columns:' + columns + '}', 'wide.css', warnings);
    assert(warnings.some((w) => w.feature === 'grid-template-columns'));
  }
});

test('unmeasured proportional labels keep a diagnostic and do not size each row independently', (t) => {
  const css = '.tags {display:grid; grid-template-columns:auto 1fr}';
  const warnings = [];
  compileRules(css, 'tags.css', warnings);
  assert.deepEqual(
    warnings.map((w) => w.feature),
    ['grid-template-columns'],
  );
  const tags = render(
    t,
    css,
    jsx('div', {
      className: 'tags',
      children: [1, 2, 3, 4].map((n) => jsx('span', { children: n }, n)),
    }),
  );
  assert.equal(tags.kind, 'Grid');
  assert.equal(tags.props.columns, 2);
});

test('monospace input sizes match the Electron 2x field reference across fonts and character counts', (t) => {
  const counts = [2, 6, 10, 20, 30];
  // Measured in an Electron BrowserWindow with the SDK font, on macOS.
  const expected = [
    [10, 38, 62, 86, 146, 206],
    [12, 41.5, 70, 99, 171, 243],
    [13, 43.5, 75.5, 107.5, 187.5, 267.5],
    [14, 45, 79, 113, 198, 283],
    [16, 48.5, 86.5, 125, 221, 317],
  ];
  const css = `
    section { display:grid; grid-template-columns:1fr auto auto auto auto auto }
    input { width:100%; font-family:var(--font-mono,monospace); border:1px solid #888; padding:5px 10px }
  `;
  for (const [fontSize, ...widths] of expected) {
    const panel = render(
      t,
      css,
      jsx('section', {
        children: [
          jsx('label', { children: 'Lengths' }, 'legend'),
          ...counts.map((size) => jsx('input', { type: 'text', size, style: { fontSize } }, size)),
        ],
      }),
    );
    assert.deepEqual(
      panel.children.slice(1).map((c) => c.props.layout.width),
      widths,
      'font-size ' + fontSize,
    );
  }
});

test('a booking form sizes automatic columns across rows, including when the longest input is removed', (t) => {
  const css = `
    .booking {display:grid; grid-template-columns:auto 1fr auto 24px; gap:8px 6px}
    label,input {font-family:var(--font-mono,monospace);font-size:12px}
    input {width:100%;border:1px solid #888; padding:5px 10px}
  `;
  const seats = [
    jsx('label', { children: 'Seat' }, 'a'),
    jsx('div', { children: 'Row 2' }, 'b'),
    jsx('input', { size: 10 }, 'c'),
    jsx('button', { children: '+' }, 'd'),
    jsx('label', { children: 'Luggage' }, 'e'),
    jsx('div', { children: '10 kg' }, 'f'),
    jsx('input', { size: 20 }, 'g'),
    jsx('button', { children: '-' }, 'h'),
    jsx('div', { style: { width: 40, marginLeft: 2 } }, 'i'),
  ];
  for (const [items, width] of [
    [seats, 171],
    [seats.slice(0, 6), 99],
  ]) {
    const grid = render(t, css, jsx('div', { className: 'booking', children: items }));
    assert.equal(grid.props.gap, 8);
    assert.equal(grid.children.length, Math.ceil(items.length / 4));
    for (const row of grid.children) {
      assert.equal(row.props.gap, 6);
      assert(Math.abs(row.children[0].props.layout.width - 50.4) < 1e-10);
      assert.deepEqual(
        row.children.slice(1).map((c) => c.props.layout.width ?? c.props.layout.flex),
        [1, width, 24],
      );
      assert(!row.children.some((c) => c.events.includes('measure')));
    }
    assert.deepEqual(grid.children.at(-1).children.at(-1).children, []);
  }
});

test('repeated explicit width headers and empty cells reserve equal automatic tracks without observers', () => {
  const style = { 'grid-template-columns': 'auto auto 1fr' };
  const items = Array.from({ length: 1500 }, (_, i) => ({
    key: i,
    props: { tag: 'div', attrs: {}, computed: { width: (i % 10) + 40 + 'px', 'margin-left': '4px' } },
  }));
  const rows = mixedGrid(style, {}, items, (props, children) => ({ props, children })).content;
  assert.equal(rows.length, 500);
  for (const row of rows) {
    assert.deepEqual(
      row.children.map((c) => c.props.layout.width),
      [53, 53, undefined],
    );
    assert(!row.children.some((c) => Object.hasOwn(c.props, 'onMeasure')));
  }
});

test('keyed grid buttons move within a row, then release their handlers on close', async () => {
  if (!globalThis.gc) {
    execFileSync(
      process.execPath,
      ['--expose-gc', '--test-name-pattern=^keyed grid buttons', import.meta.filename],
      { env: { ...process.env, NODE_TEST_CONTEXT: undefined }, timeout: 10000 },
    );
    return;
  }
  const refs = [];
  let receive, ops;
  let clicks = 0;
  const registration = registerHostReactView(
    {
      onDidReceiveMessage(_, fn) {
        receive = fn;
        return {
          dispose() {
            receive = null;
          },
        };
      },
      postMessage(_, message) {
        ops = message.ops;
      },
    },
    'buttons',
    () => {
      const [flip, setFlip] = useState(false);
      const data = { labels: flip ? ['B', 'A', 'C'] : ['A', 'B', 'C'] };
      refs.push(new WeakRef(data));
      return jsx('div', {
        style: { display: 'grid', gridTemplateColumns: '60px 1fr' },
        children: data.labels.map((name, index) =>
          jsx(
            'button',
            {
              children: name,
              onClick() {
                assert.equal(data.labels[index], 'A');
                clicks++;
                setFlip(!flip);
              },
            },
            name,
          ),
        ),
      });
    },
  );
  const send = (kind, event) => receive({ kind, instanceId: 'buttons', event });
  try {
    for (let i = 0; i < 100; i++) {
      send('host-ui.open');
      const first = ops[0].node.children[0].children[0];
      const click = { type: 'click', nodeId: first.children[0].id };
      send('host-ui.event', click);
      const moved = ops.find((op) => op.op === 'insert' && op.node.id === first.id);
      assert.equal(moved.index, 1);
      assert.equal(moved.node.children[0].id, click.nodeId);
      // React can emit the width update after moving the old cell.
      const update = ops.findLast((op) => op.op === 'replaceProps' && op.nodeId === first.id);
      assert.equal((update ?? moved.node).props.layout.flex, 1);
      send('host-ui.event', click);
      send('host-ui.close');
      send('host-ui.event', click);
    }
  } finally {
    registration.dispose();
  }
  assert.equal(clicks, 200);
  assert.equal(refs.length, 300);
  for (let i = 0; i < 3; i++) {
    await new Promise((resolve) => setImmediate(resolve));
    globalThis.gc();
  }
  assert.equal(refs.filter((ref) => ref.deref()).length, 0);
});

test('Database V1 reserves the missing fifth column and keeps mapping and connection ratios', (t) => {
  const repo = resolve(import.meta.dirname, '../../../../../netcatty-database-plugin');
  const file = spawnSync(
    'git',
    ['-C', repo, 'show', 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad:src/style.css'],
    { encoding: 'utf8' },
  );
  if (file.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
  const warnings = [];
  compileRules(file.stdout, 'style.css', warnings);
  assert.deepEqual(
    warnings.filter((w) => w.feature === 'grid-template-columns').map((w) => w.line),
    [2289],
  );
  const row = (className, tags) =>
    jsx(
      'div',
      {
        className,
        children: tags.map((tag, i) =>
          jsx(tag, { type: 'text', className: tag === 'input' ? 'ndb-mono' : undefined }, i),
        ),
      },
      className,
    );
  const page = render(
    t,
    file.stdout,
    jsx('div', {
      className: 'ndb-workbench',
      children: [
        row('ndb-form-grid ndb-grid-host-port', ['label', 'label']),
        row('ndb-mapping-row', ['span', 'span', 'select']),
        row('ndb-create-col-row', ['input', 'input', 'input', 'button']),
      ],
    }),
  );
  const [endpoint, mapping, create] = page.children;
  const widths = (row) => row.children.map((x) => x.props.layout.flex ?? x.props.layout.width ?? 'auto');
  assert.deepEqual(widths(endpoint), [2, 1]);
  assert.deepEqual(widths(mapping), [1, 16, 1]);
  assert.deepEqual(widths(create), [1.3, 1.2, 171, 'auto', 28]);
  assert.deepEqual(create.children[2].props.layout, { width: 171, minWidth: 0, flexShrink: 1 });
  assert.equal(create.props.gap, 6);
  assert.equal(create.props.align, 'center');
  assert.equal(create.children[3].children[0].kind, 'Button');
  assert.deepEqual(create.children[4].children, []);
});

test('auto-sized ticket fields use the requested character count, once per edge, and can shrink', (t) => {
  const css = `
    .ticket { display:grid; grid-template-columns:1fr auto auto auto auto auto auto }
    input { width:100%; font-family:monospace; font-size:10px; padding:2px 5px; border-right:2px solid #000 }
    .limited { max-width:60px }
    .wide { min-width:75px }
    .fixed { width:80px }
    .sans { font-family:sans-serif }
  `;
  const ticket = render(
    t,
    css,
    jsx('section', {
      className: 'ticket',
      children: [
        jsx('label', { children: 'Code' }, 'label'),
        jsx('input', { size: '8' }, 'code'),
        jsx('input', { size: 0 }, 'default'),
        jsx('input', { className: 'limited', size: 999999 }, 'limited'),
        jsx('input', { className: 'wide', size: 2 }, 'wide'),
        jsx('input', { className: 'fixed' }, 'fixed'),
        jsx('input', { className: 'sans' }, 'sans'),
      ],
    }),
  );
  assert.deepEqual(
    ticket.children.slice(1).map((c) => c.props.layout),
    [
      { width: 60, minWidth: 0, flexShrink: 1 },
      { width: 132, minWidth: 0, flexShrink: 1 },
      { width: 60, minWidth: 0, flexShrink: 1 },
      { width: 75, minWidth: 75, flexShrink: 1 },
      { flexShrink: 0 },
      { flexShrink: 0 },
    ],
  );
});

test('an opaque component with a tag prop keeps its own auto sizing', (t) => {
  const Badge = ({ tag }) => jsx('span', { children: tag });
  const page = render(
    t,
    'aside {display:grid;grid-template-columns:1fr auto}',
    jsx('aside', {
      children: [jsx('span', { children: 'Status' }, 's'), jsx(Badge, { tag: 'input' }, 'badge')],
    }),
  );
  assert.equal(page.children[1].children[0].children[0].text, 'input');
  assert.deepEqual(page.children[1].props.layout, { flexShrink: 0 });
});

test('a narrow responsive card layout keeps a flexible single column below its preferred width', (t) => {
  const template = 'repeat(auto-fit, minmax(min(100%, 220px), 1fr))';
  const css = '.cards { display:grid; grid-template-columns:' + template + '; width:180px; gap:8px }';
  const warnings = [];
  compileRules(css, 'cards.css', warnings);
  assert.deepEqual(warnings, []);
  const cards = render(
    t,
    css,
    jsx('section', { className: 'cards', children: [1, 2].map((n) => jsx('div', { children: n }, n)) }),
  );
  assert.equal(cards.kind, 'Grid');
  assert.equal(cards.props.layout.width, 180);
  assert.equal(cards.props.layout.minWidth, undefined);
  assert.equal(cards.props.columns, 1);
  assert.equal(cards.props.minColumnWidth, 220);
  assert.equal(cards.props.collapseEmpty, true);
  for (const bad of [
    'min(80%,220px)',
    'min(100%,0px)',
    'min(100%,65537px)',
    'min(100%,2em)',
    '2min(100%,15px)',
  ]) {
    const reports = [];
    compileRules(css.replace('min(100%, 220px)', bad), 'cards.css', reports);
    assert(
      reports.some((w) => w.feature === 'grid-template-columns'),
      bad,
    );
  }
});

test('layered card blocks underlying input, keeps decorations transparent to events and rotates the icon', (t) => {
  const root = render(
    t,
    `
    aside, .watermark {position:absolute;z-index:4;}
    .watermark {pointer-events:none;}
    img {width:16px;height:16px; transform:rotate(180deg);}
    input,select {font-family:var(--font-mono, monospace);}
    select {padding:3px 8px;border:1px solid #888;min-height:32px;}
  `,
    jsx('aside', {
      children: [
        jsx('div', { className: 'watermark' }, 'deco'),
        jsx('img', { src: 'asset:prev.svg' }, 'icon'),
        jsx('input', { type: 'text' }, 'name'),
        jsx('select', { children: jsx('option', { value: 't', children: 'Test' }) }, 'select'),
      ],
    }),
  );
  assert.equal(root.props.layout.occlude, true);
  const [decoration, image, input, select] = root.children;
  assert.equal(decoration.props.layout.occlude, undefined);
  assert.equal(image.props.rotate180, true);
  assert.equal(input.props.layout.monospace, true);
  assert.equal(select.props.layout.monospace, true);
  assert.equal(select.props.layout.minHeight, 32);
  assert.equal(select.props.layout.border, 'all');
  assert.equal(select.props.layout.pl, 8);
  assert.equal(select.props.layout.pr, 8);
  assert.equal(select.props.layout.pt, undefined);
});

test('a styled borderless select keeps authored insets without a native frame', (t) => {
  const {props} = render(t,
    'select { min-height:24px; border:0; border-radius:0; padding:2px 7px; background:#eee; }',
    jsx('select', {children: jsx('option', {value:'A', children:'A'})}));
  assert.equal(props.layout.radiusPx,0);
  assert.equal(props.layout.minHeight,24);
  assert.equal(props.layout.pl,7);
  assert.equal(props.layout.pr,7);
  assert.equal(props.layout.border,undefined);
});
