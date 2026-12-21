import assert from 'node:assert/strict';
import { test } from 'node:test';
import { box, flow, imageMask, outerShadow, typography } from './layout.mjs';
import { bindEnvironment, registerHostReactView, jsx, PluginSplitPane } from './runtime.mjs';
import { compileRules } from './style.mjs';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { indexRules } from './match.mjs';
import { themeVariables } from './styles-values.mjs';

test('CSS boxes preserve edges, theme alpha, and flow direction', () => {
  assert.deepEqual(
    box({
      padding: '1px 2px 3px 4px',
      'padding-left': '8px',
      position: 'absolute',
      right: '0',
      bottom: '4px',
      top: '0',
      background: '#fff',
      border: '1px solid #0008',
    }),
    {
      pt: 1,
      pr: 2,
      pb: 3,
      pl: 8,
      absolute: true,
      right: 0,
      bottom: 4,
      top: 0,
      backgroundRgba: 0xffffffff,
      border: 'all',
      borderRgba: 0x00000088,
    },
  );
  assert.deepEqual(box({ margin: '0 auto', 'max-width': '820px' }), {
    mt: 0,
    mb: 0,
    centerX: true,
    width: '100%',
    maxWidth: 820,
  });
  assert.equal(flow({ display: 'grid', 'grid-template-columns': 'repeat(2,minmax(0,1fr))' }).columns, 2);
  assert.equal(flow({ display: 'inline-flex', 'justify-content': 'space-between' }).justify, 'between');
  assert.equal(typography('p', { 'font-size': '13px', 'line-height': '1.5' }).lineHeight, 19.5);
  assert.equal(box({ width: '120%', height: '-10px' }).width, undefined);
});

test('auto margins consume remaining space along the specified side', () => {
  assert.deepEqual(box({ 'margin-left': 'auto' }), { ml: 'auto' });
  assert.deepEqual(box({ 'margin-top': 'auto', 'margin-right': 'auto' }), { mt: 'auto', mr: 'auto' });
  assert.deepEqual(box({ 'margin-inline-start': 'auto', 'margin-inline-end': '2px' }), { ml: 'auto', mr: 2 });
  assert.deepEqual(box({ margin: '0 auto', 'margin-left': '4px' }), { mt: 0, mr: 'auto', mb: 0, ml: 4 });
  assert.deepEqual(box({ margin: '1px 0 auto 2px' }), { mt: 1, mr: 0, mb: 'auto', ml: 2 });
  assert.deepEqual(box({ padding: 'auto' }), {});
});

test('a mounted source view reacts to its own width and theme without remounting or leaking subscriptions', async () => {
  const css = compileRules(
    '.list{display:grid;grid-template-columns:repeat(2,1fr);background:hsl(var(--background))}@container(max-width:780px){.list{grid-template-columns:1fr}}',
    'view.css',
    [],
  );
  let receive, onNext;
  const changes = new Set(),
    messages = [];
  const views = {
    onDidReceiveMessage(id, cb) {
      receive = cb;
      return {
        dispose() {
          receive = null;
        },
      };
    },
    postMessage(_, msg) {
      messages.push(msg);
      onNext?.();
    },
  };
  bindEnvironment(views, {
    theme: 'light',
    onDidChange(handler) {
      changes.add(handler);
      return {
        dispose() {
          changes.delete(handler);
        },
      };
    },
  });
  function Page() {
    return jsx('section', {
      className: 'list',
      children: [
        jsx('button', {
          children: [jsx('strong', { children: 'Title' }), jsx('span', { children: 'Description' })],
        }),
        jsx('select', {
          value: 'b',
          children: [
            jsx('option', { value: 'a', children: 'Alpha' }),
            jsx('option', { value: 'b', children: 'Beta' }),
          ],
        }),
      ],
    });
  }
  const h = registerHostReactView(views, 'view', Page, css);
  const open = (instanceId) => receive({ kind: 'host-ui.open', instanceId });
  const resize = (instanceId, width) => receive({ kind: 'host-ui.viewport', instanceId, width, height: 760 });
  open('a');
  const grid = messages.at(-1).ops[0].node;
  assert.equal(grid.props.columns, 2);
  assert.equal(grid.children[0].props.title, 'Title');
  assert.equal(grid.children[0].children[0].children.length, 2);
  assert.equal(grid.children[1].props.options[1].label, 'Beta');
  assert(!grid.children[1].children?.length);
  open('b');
  assert.equal(changes.size, 2);
  messages.length = 0;
  resize('a', 760);
  assert.equal(messages.length, 1);
  assert.equal(messages[0].instanceId, 'a');
  assert(
    messages[0].ops.some((op) => op.op === 'replaceProps' && op.nodeId === grid.id && op.props.columns === 1),
  );
  resize('a', 760);
  resize('a', -1);
  resize('a', 1e7);
  assert.equal(messages.length, 1);
  receive({ kind: 'host-ui.close', instanceId: 'a' });
  assert.equal(changes.size, 1);
  resize('a', 1100);
  assert.equal(messages.length, 1);
  const refresh = new Promise((resolve) => {
    onNext = resolve;
  });
  changes.forEach((cb) => cb({ theme: 'dark' }));
  await refresh;
  onNext = undefined;
  assert.equal(messages.at(-1).instanceId, 'b');
  assert(
    messages
      .at(-1)
      .ops.some(
        (op) =>
          op.op === 'replaceProps' &&
          op.props.layout?.backgroundRgba !== undefined &&
          op.props.layout.backgroundRgba !== grid.props.layout.backgroundRgba,
      ),
  );
  h.dispose();
  assert.equal(changes.size, 0);
});

test('single-line fields include the edges once and preserve explicit and multiline sizes', () => {
  const css = compileRules(
    'input,textarea{min-height:30px;padding:5px 10px;border:1px solid #fff;line-height:18px}' +
      '.large{line-height:24px}.fixed{height:40px}',
    'field.css',
    [],
  );
  let receive, tree;
  const views = {
    onDidReceiveMessage(_, fn) {
      receive = fn;
      return {
        dispose() {
          receive = null;
        },
      };
    },
    postMessage(_, msg) {
      tree = msg.ops[0].node;
    },
  };
  const view = registerHostReactView(
    views,
    'fields',
    () =>
      jsx('div', {
        children: [
          jsx('input', { type: 'search' }),
          jsx('input', { className: 'large' }),
          jsx('input', { className: 'fixed' }),
          jsx('textarea', { rows: 3 }),
        ],
      }),
    css,
  );
  try {
    receive({ kind: 'host-ui.open', instanceId: 'a' });
    assert.deepEqual(
      tree.children.map((n) => n.props.layout.height),
      [30, 36, 40, undefined],
    );
  } finally {
    view.dispose();
  }
});

test('split handles use ordinary styling, fixed limits and no host widget', () => {
  const css = compileRules('.thin > [data-split-handle]{width:1px!important}', 'split.css', []);
  for (const [className, width] of [
    ['normal', 5],
    ['thin', 1],
  ]) {
    let receive, tree;
    const views = {
      onDidReceiveMessage(_, fn) {
        receive = fn;
        return {
          dispose() {
            receive = null;
          },
        };
      },
      postMessage(_, msg) {
        tree = msg.ops[0].node;
      },
    };
    const view = registerHostReactView(
      views,
      'view',
      () =>
        jsx(PluginSplitPane, {
          className,
          initialSize: 900,
          minSize: 100,
          maxSize: 300,
          children: [jsx('span', { children: 'one' }), jsx('span', { children: 'two' })],
        }),
      css,
    );
    receive({ kind: 'host-ui.open', instanceId: 'one' });
    assert.equal(tree.kind, 'Stack');
    assert.equal(tree.children[0].props.layout.width, 300);
    assert.equal(tree.children[1].props.layout.width, width);
    assert.equal(tree.children[2].props.layout.flex, 1);
    view.dispose();
  }
});

test('shadow, dash and self alignment preserve bounds without forwarding arbitrary CSS', () => {
  assert.deepEqual(
    box({
      'box-shadow': '0 12px 32px rgba(0, 0, 0, 0.24)',
      'align-self': 'center',
      border: '1px dashed #0008',
    }),
    {
      shadow: { x: 0, y: 12, blur: 32, spread: 0, colorRgba: 61 },
      alignSelf: 'center',
      dashed: true,
      border: 'all',
      borderRgba: 136,
    },
  );
  assert.equal(outerShadow('0 0 0 -2px #fff').spread, -2);
  for (const invalid of [
    'none',
    '0 0 -1px #fff',
    '0 129px #000',
    'inset 0 1px #fff',
    '0 0 red, 0 0 blue',
    '0 0 65px #000',
  ])
    assert.equal(outerShadow(invalid), undefined);
});

test('only monochromatic image filters produce a mask', () => {
  assert.equal(imageMask('brightness(0) invert(1)'), 'white');
  assert.equal(imageMask('brightness(14%) contrast(1.5)'), 'black');
  for (const value of [
    'brightness(1.06)',
    'invert(1)',
    'blur(2px) brightness(0)',
    'brightness(0.1)',
    'brightness(0) invert(0.5)',
  ])
    assert.equal(imageMask(value), undefined);
});

test('responsive grids size to the pane and preserve whether empty tracks collapse', () => {
  const grid = (template) => flow({ display: 'grid', 'grid-template-columns': template, gap: '8px' });
  assert.deepEqual(grid('repeat(auto-fill, minmax(260px, 1fr))'), {
    columns: 1,
    gap: 8,
    minColumnWidth: 260,
    collapseEmpty: false,
  });
  assert.deepEqual(grid('repeat(auto-fit,minmax(120px,1fr))'), {
    columns: 1,
    gap: 8,
    minColumnWidth: 120,
    collapseEmpty: true,
  });
  for (const template of ['repeat(auto-fill,minmax(0px,1fr))', 'repeat(auto-fit,minmax(220px,2fr))'])
    assert.equal(grid(template).minColumnWidth, undefined);
  const label = typography('span', { 'white-space': 'nowrap' });
  assert.equal(label.noWrap, true);
  assert.equal(label.truncate, undefined);
});

test('focus rings preserve box size, disappear on blur and reject unsupported decorations', () => {
  const warnings = [];
  const match = indexRules(
    compileRules(
      `
    button { width:80px; border:1px solid #369; color:#fb8; box-shadow:0 2px 4px #0005 }
    button:focus-visible { outline:2px solid currentColor; outline-offset:-1px }
    button.flat:focus-visible { outline:none }
    .chip { outline:2px solid #36c; outline-offset:2px }
    .dotted { outline:1px dotted red }
    .dense { outline:33px solid red }
  `,
      'keys.css',
      warnings,
    ),
  );
  const control = (c, focusVisible) => box(match('button', c, {}, null, { focusVisible }));
  const initial = control('', false);
  const active = control('', true);
  assert.equal(active.width, initial.width);
  assert.equal(active.border, initial.border);
  assert.equal(active.borderRgba, 0xffbb88ff);
  assert.deepEqual(active.shadow, { x: 0, y: 0, blur: 0, spread: 1, colorRgba: 0xffbb88ff });
  assert.deepEqual(control('flat', true), initial);
  assert.deepEqual(control('', false), initial);
  assert.deepEqual(box(match('span', 'chip')).shadow, {
    x: 0,
    y: 0,
    blur: 0,
    spread: 2,
    colorRgba: 0x3366ccff,
  });
  assert.equal(box(match('span', 'dotted')).shadow, undefined);
  assert.equal(box(match('span', 'dense')).shadow, undefined);
  assert.equal(warnings.filter((w) => w.feature === 'outline-offset').length, 2);
  assert.equal(warnings.filter((w) => w.feature === 'outline').length, 3);
});

test('brightness changes painted colors once per layer, including text, keeping alpha and authored values', () => {
  const match = indexRules(
    compileRules(
      `
    .gallery { color:#204060; border:1px solid #80a0c0; background:#40608080; }
    .gallery:hover { filter: brightness(50%) }
    .photo { filter:brightness(4) }
    .photo span { filter:none }
    .custom { filter:brightness(0) blur(5px); background:#4080c0 }
  `,
      'paint.css',
    ),
  );
  const parent = match('div', 'gallery', {}, null, { hover: true });
  const photo = match('div', 'photo', {}, parent);
  const child = match('span', '', {}, photo);
  assert.equal(box(parent).backgroundRgba, 0x20304080);
  assert.equal(box(parent).borderRgba, 0x405060ff);
  assert.equal(typography('div', parent).colorRgba, 0x102030ff);
  assert.equal(typography('div', photo).colorRgba, 0x408080ff);
  assert.equal(typography('span', child).colorRgba, 0x408080ff);
  assert.equal(child.color, '#204060');
  assert.equal(box(match('div', 'gallery')).backgroundRgba, 0x40608080);
  assert.equal(box(match('div', 'custom')).backgroundRgba, 0x4080c0ff);
  assert.equal(box({ background: '#fff8', filter: 'brightness(0)' }).backgroundRgba, 0x00000088);
  assert.equal(box({ background: '#fff8', filter: 'brightness(-1)' }).backgroundRgba, 0xffffff88);
});

test('flex main-axis spacing honors overrides without mixing sibling directions', () => {
  const warnings = [];
  const match = indexRules(
    compileRules(
      `
    .list { display:flex; gap:8px 12px }
    .column { flex-direction:column }
    .custom { row-gap:4px; column-gap:6px }
    .reset { gap:7px }
    .grid { display:grid; gap:8px 12px }
    .wrap { display:flex; flex-wrap:wrap; gap:2px 4px }
  `,
      'spacing.css',
      warnings,
    ),
  );
  const gap = (c) => flow(match('div', c)).gap;
  assert.equal(gap('list'), 12);
  assert.equal(gap('list column'), 8);
  assert.equal(gap('list custom'), 6);
  assert.equal(gap('list column custom'), 4);
  assert.equal(gap('list column custom reset'), 7);
  assert.equal(gap('grid'), 12);
  assert.equal(gap('wrap'), 4);
  assert.equal(flow(match('div', 'wrap')).rowGap, 2);
  assert.equal(flow(match('div', 'wrap column')).rowGap, 2);
  assert.equal(gap('wrap column'), 4);
  assert.equal(flow({ display: 'flex', 'flex-wrap': 'wrap', 'column-gap': '5px' }).rowGap, 0);
  assert.equal(flow({ display: 'flex', gap: '3px 4px 5px' }).gap, undefined);
  assert.equal(flow({ display: 'flex', gap: '-3px 4px' }).gap, undefined);
  assert.equal(flow({ display: 'flex', 'row-gap': '5px' }).gap, undefined);
  assert.equal(flow({ display: 'flex', 'flex-direction': 'column', 'column-gap': '5px' }).gap, undefined);
  assert.deepEqual(
    warnings.filter((w) => w.feature === 'gap').map((w) => w.line),
    [],
  );
});

test('box resets drop earlier constraints without dropping other dimensions', () => {
  const warnings = [];
  const match = indexRules(
    compileRules(
      `
    .photo { height:24px; width:160px; min-height:12px; max-height:300px; max-width:480px }
    .full { --limit:none; max-height:var(--limit); height:auto }
    .note { max-width:none; width:auto; height:0 }
    .unsupported { min-height:auto; height:none; max-height:auto; width:65537px; max-width:130% }
  `,
      'cards.css',
      warnings,
    ),
  );
  const layout = (cls) => box(match('div', 'photo ' + cls));
  assert.deepEqual(layout('full'), { minHeight: 12, width: 160, maxWidth: 480 });
  assert.deepEqual(layout('note'), { height: 0, minHeight: 12, maxHeight: 300 });
  assert.deepEqual(
    warnings.map((w) => w.feature),
    ['min-height', 'height', 'max-height', 'width', 'max-width'],
  );
});

test('longhands and shorthand follow cascade order without hiding grid or wrap limitations', () => {
  const warnings = [];
  const match = indexRules(
    compileRules(
      `
    .grid { display:grid }
    .col { display:grid; column-gap:8px }
    .row { display:grid; row-gap:6px }
    .both { display:grid; gap:2px 7px; row-gap:3px }
    .reset { display:grid; gap:5px }
    .bad { display:grid; gap:2px 3px 4px; column-gap:2px 4px; row-gap:65537px }
    .wrap { display:flex; flex-wrap:wrap; gap:2px 7px }
  `,
      'tiles.css',
      warnings,
    ),
  );
  const grid = (cls) => flow(match('div', cls));
  assert.deepEqual(grid('col'), { columns: 1, gap: 8, rowGap: 0 });
  assert.deepEqual(grid('row'), { columns: 1, gap: undefined, rowGap: 6 });
  assert.deepEqual(grid('both'), { columns: 1, gap: 7, rowGap: 3 });
  assert.deepEqual(grid('col row both reset'), { columns: 1, gap: 5 });
  assert.deepEqual(grid('bad'), { columns: 1, gap: undefined });
  assert.deepEqual(
    warnings.map((w) => w.feature),
    ['gap', 'column-gap', 'row-gap'],
  );
});

test('static diagnostics retain nonrepresentable rotations and filters', () => {
  const warnings = [];
  compileRules(
    `
    .a { transform:translateY(-50%); transform-origin:0 50%; }
    .b { transform:rotate(15deg); transform-origin:4px 5px; }
    .c { transform:translate(1px) skew(30deg); }
    .d { filter:brightness(1.06); }
    .e { display:flex; flex-wrap:wrap; row-gap:1px; column-gap:2px }
  `,
    'motion.css',
    warnings,
  );
  assert.deepEqual(
    warnings.map((w) => w.feature),
    ['transform', 'transform-origin', 'transform', 'filter'],
  );
});

for (const [plugin, rev] of [
  ['database', 'cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad'],
  ['monitor', 'd2fa46fc8c50318e1898b60d85cb168e7276d01b'],
]) {
  test('V1 ' + plugin + ' form control states and metric spacing across both themes', (t) => {
    const repo = resolve(import.meta.dirname, '../../../../../netcatty-' + plugin + '-plugin');
    const file = spawnSync('git', ['-C', repo, 'show', rev + ':src/style.css'], { encoding: 'utf8' });
    if (file.status !== 0) return t.skip('Pinned V1 stylesheet unavailable');
    const match = indexRules(compileRules(file.stdout, 'style.css'));
    for (const theme of ['dark', 'light']) {
      const root = match(
        'div',
        plugin === 'database' ? 'ndb-workbench' : 'nm-root',
        { 'data-theme': theme },
        null,
        { variables: themeVariables(theme) },
      );
      const primary = theme === 'dark' ? 0x38bdffff : 0x0088ffff;
      if (plugin === 'monitor') {
        const input = box(match('input', 'nm-input', {}, root, { focus: true, focusVisible: true }));
        assert.equal(input.borderRgba, primary);
        assert.equal(input.shadow, undefined);
        assert.deepEqual(flow(match('div', 'nm-meta-grid', {}, root)), { columns: 2, gap: 12, rowGap: 8 });
        const panel = (extra) => box(match('div', 'nm-log-panel ' + extra, {}, root));
        assert.equal(panel('').maxHeight, 300);
        assert(!Object.hasOwn(panel('nm-log-panel-editor'), 'maxHeight'));
        assert(!Object.hasOwn(box(match('textarea', 'nm-textarea', {}, root)), 'height'));
      } else {
        const pending = flow(match('div', 'ndb-pending-bar', {}, root));
        assert.deepEqual([pending.gap, pending.rowGap, pending.wrap], [10, 8, true]);
        const button = (state, disabled = false) =>
          box(match('button', 'ndb-btn ndb-btn-primary', { disabled }, root, state));
        assert.equal(button({ hover: true }).backgroundRgba, theme === 'dark' ? 0x3bc8ffff : 0x0090ffff);
        assert.equal(button({ hover: true }, true).backgroundRgba, primary);
        assert.equal(button({}).backgroundRgba, primary);
        for (const type of ['text', 'number', 'password']) {
          const input = box(match('input', 'ndb-mono', { type }, root, { focus: true, focusVisible: true }));
          assert.equal(input.borderRgba, primary);
          assert.equal(input.shadow.colorRgba, primary);
          assert.equal(input.shadow.spread, 1);
          assert.equal(box(match('input', 'ndb-mono', { type }, root, { focus: true })).shadow, undefined);
        }
        const picked = box(match('button', 'ndb-color-swatch ndb-swatch-amber is-chosen', {}, root));
        assert.equal(picked.radiusPx, 10);
        assert.equal(picked.shadow.colorRgba, primary);
        assert.equal(picked.backgroundRgba, 0xf59e0bff);
        assert.equal(flow(match('div', 'ndb-toolbar ndb-mqtt-toolbar', {}, root)).gap, 8);
        assert.equal(flow(match('div', 'ndb-pending-bar', {}, root)).gap, 10);
      }
    }
  });
}

test('absolute stacking accepts signed integers but keeps ambiguous declarations diagnostic', () => {
  const review = [];
  compileRules(`
    .back {position:absolute; z-index:-1}
    .top {position:absolute; z-index:2147483647}
    .automatic {z-index:auto}
    .inline {position:relative; z-index:1}
    .ambiguous {z-index:1}
    .fractional {position:absolute; z-index:0.5}
    .oversize {position:absolute; z-index:2147483648}
  `, 'layers.css', review);
  assert.deepEqual(review.map(d => d.line), [5, 6, 7, 8]);
  const layer = z => box({position:'absolute', 'z-index':z}).layer;
  assert.equal(layer('auto'), undefined);
  assert.equal(layer('1.5'), undefined);
  assert.equal(layer('+5'), 5);
  assert.equal(layer('9'.repeat(500)), 2147483647);
  assert.equal(layer('-2147483649'), -2147483648);
  assert.equal(box({position:'relative','z-index':'2'}).layer, undefined);
});
