import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFile, mkdtemp, rm, writeFile, mkdir, cp, readdir, symlink } from 'node:fs/promises';
import { spawnSync } from 'node:child_process';
import { resolve, join } from 'node:path';
import React, { createElement, useEffect, useState } from './author-react.mjs';
import { registerHostReactView, jsx, PluginPopover } from './runtime.mjs';
import { compileRules } from './style.mjs';
import { basicViews, basicKinds } from './boundary.mjs';

test('the source target never sends high-level or unknown nodes, including nested ones', async () => {
  const schema = JSON.parse(
    await readFile(
      resolve(import.meta.dirname, '../../../plugin-contract/schema/plugin-contract.schema.json'),
    ),
  );
  const kinds = schema.$defs.SemanticPrimitiveKind.enum;
  for (const kind of basicKinds) assert(kind === 'text' || kinds.includes(kind));
  const sent = [];
  const views = basicViews({
    postMessage(id, m) {
      sent.push([id, m]);
    },
  });
  for (const kind of [
    'CodeEditor',
    'DataGrid',
    'SplitPane',
    'ErCanvas',
    'MetricChart',
    'BiChart',
    'Table',
    'Unknown',
  ]) {
    const msg = {
      kind: 'host-ui.v2.update',
      ops: [{ op: 'insert', node: { kind: 'Stack', children: [{ kind }] } }],
    };
    assert.throws(() => views.postMessage('view', msg), /Unsupported host element/);
  }
  assert.equal(sent.length, 0);
});

test('JSX and both React.createElement forms share hooks, styles and lifecycle', () => {
  const diagnostics = [];
  const rules = compileRules(
    '.a {display:flex;gap:4px}\n.a.b { gap:8px; filter:blur(2px) }',
    'screen.css',
    diagnostics,
  );
  assert.equal(diagnostics.length, 1);
  assert.equal(diagnostics[0].line, 2);
  const messages = [];
  let cb,
    live = 0;
  function Page() {
    const [count, set] = useState(0);
    useEffect(() => {
      live++;
      return () => {
        live--;
      };
    }, []);
    return React.createElement(
      'section',
      { className: 'a b' },
      createElement('button', { onClick: () => set((n) => n + 1) }, 'Next'),
      jsx('span', { children: String(count) }),
    );
  }
  const handle = registerHostReactView(
    {
      onDidReceiveMessage(id, listener) {
        cb = listener;
        return {
          dispose() {
            cb = undefined;
          },
        };
      },
      postMessage(id, m) {
        messages.push(m);
      },
    },
    'page',
    Page,
    rules,
  );
  for (let i = 0; i < 100; i++) {
    const instanceId = String(i);
    cb({ kind: 'host-ui.open', instanceId });
    const node = messages.at(-1).ops[0].node;
    assert.equal(node.kind, 'Stack');
    assert.equal(node.props.gap, 8);
    assert.equal(node.props.direction, 'row');
    assert.equal(node.children[0].kind, 'Button');
    assert.equal(node.children[1].children[0].text, '0');
    assert.equal(live, 1);
    const event = { type: 'click', nodeId: node.children[0].id, eventId: 1 };
    cb({ kind: 'host-ui.event', instanceId, event });
    assert(messages.at(-1).ops.some((op) => op.op === 'setText' && op.text === '1'));
    cb({ kind: 'host-ui.close', instanceId });
    assert.equal(live, 0);
    messages.length = 0;
    cb({ kind: 'host-ui.event', instanceId, event });
    assert.equal(messages.length, 0);
  }
  handle.dispose();
  assert.equal(cb, undefined);
});

test('a plain browser plugin keeps its sources and cannot select a file outside the project', async (t) => {
  const here = import.meta.dirname;
  const temp = await mkdtemp(join(here, '.test-'));
  t.after(() => rm(temp, { recursive: true, force: true }));
  const project = join(temp, 'project');
  const sample = resolve(here, '../../../../examples/plugins/lease-http');
  await mkdir(project);
  const source = await readFile(join(sample, 'browser.js'));
  const manifest = JSON.parse(await readFile(join(sample, 'netcatty.plugin.json'), 'utf8'));
  const build = async (entry, name) => {
    const json = JSON.stringify({ ...manifest, main: { browser: entry } });
    await writeFile(join(project, 'netcatty.plugin.json'), json);
    const out = join(temp, name + '.ncpkg');
    const run = spawnSync(process.execPath, [join(here, 'build.mjs'), project, out], { encoding: 'utf8' });
    assert.equal(await readFile(join(project, 'netcatty.plugin.json'), 'utf8'), json);
    assert.equal((await readdir(temp)).includes(name + '.ncpkg'), run.status === 0);
    return run;
  };
  await writeFile(join(project, 'entry.js'), source);
  const valid = await build('entry.js', 'valid');
  assert.equal(valid.status, 0, valid.stderr);
  assert.deepEqual(await readFile(join(project, 'entry.js')), source);
  await writeFile(join(temp, 'outside.js'), source);
  assert.match((await build('../outside.js', 'escape')).stderr, /file in the plugin directory/);
  if (process.platform !== 'win32') {
    await symlink('../outside.js', join(project, 'linked.js'));
    assert.match((await build('linked.js', 'link')).stderr, /file in the plugin directory/);
  }
});

test('release refuses a partial build and preserves source locations', async (t) => {
  const here = import.meta.dirname;
  const temp = await mkdtemp(join(here, '.test-'));
  t.after(() => rm(temp, { recursive: true, force: true }));
  await mkdir(join(temp, 'src'));
  await cp(
    resolve(here, '../../../../examples/plugins/source-notebook/netcatty.plugin.json'),
    join(temp, 'netcatty.plugin.json'),
  );
  await writeFile(
    join(temp, 'src/index.tsx'),
    "import rules from './style.css';\nexport const page = <article onPointerOver={()=>{}}>{rules}</article>; export default {activate(){}};",
  );
  await writeFile(join(temp, 'src/style.css'), '.test {\n filter: blur(2px);\n}');
  const out = join(temp, 'invalid.ncpkg');
  const run = spawnSync(process.execPath, [join(here, 'build.mjs'), temp, out, '--release'], {
    encoding: 'utf8',
  });
  assert.notEqual(run.status, 0);
  assert.match(run.stderr, /Release build blocked by 2 unsupported constructs/);
  assert.match(run.stderr, /src\/index\.tsx:2:30 article\.onPointerOver — /);
  assert.match(run.stderr, /src\/style\.css:2:2 filter — /);
  const { mode, diagnostics, hints } = JSON.parse(await readFile(out + '.diagnostics.json'));
  assert.equal(mode, '--release');
  assert.deepEqual(hints, []);
  assert(
    diagnostics.some(
      (d) => d.file === 'src/index.tsx' && d.line === 2 && d.feature === 'article.onPointerOver',
    ),
  );
  assert(diagnostics.some((d) => d.file === 'src/style.css' && d.line === 2 && d.feature === 'filter'));
  assert(!(await readdir(temp)).some((path) => path.endsWith('.ncpkg') || path.includes('staging-')));
});

test('release succeeds with zero blocking diagnostics and records platform-default hints', async (t) => {
  const here = import.meta.dirname;
  const temp = await mkdtemp(join(here, '.test-'));
  t.after(() => rm(temp, { recursive: true, force: true }));
  await mkdir(join(temp, 'src'));
  await cp(
    resolve(here, '../../../../examples/plugins/source-notebook/netcatty.plugin.json'),
    join(temp, 'netcatty.plugin.json'),
  );
  await writeFile(
    join(temp, 'src/Badge.tsx'),
    'export function Badge() { return <img className="glyph" src="asset:icon.svg" alt="" width={16} height={16} />; }',
  );
  await writeFile(
    join(temp, 'src/index.tsx'),
    [
      "import rules from './style.css';",
      "import { Badge } from './Badge';",
      'export const page = (',
      '  <div className="root">',
      '    <span aria-hidden="true"><Badge /></span>',
      '    <div className="layer active">{rules.length}</div>',
      '  </div>',
      ');',
      'export default { activate() {} };',
    ].join('\n'),
  );
  await writeFile(
    join(temp, 'src/style.css'),
    [
      '.root { -webkit-font-smoothing: antialiased; will-change: transform; }',
      '.layer { position: absolute; pointer-events: none; z-index: 1; }',
      '.layer.active { z-index: 2; }',
    ].join('\n'),
  );
  const out = join(temp, 'clean.ncpkg');
  const fixedClock = spawnSync(process.execPath, [join(here, 'build.mjs'), temp, out, '--release'], {
    encoding: 'utf8',
    env: { ...process.env, NETCATTY_BASELINE_EPOCH_MS: '1700000000000' },
  });
  assert.notEqual(fixedClock.status, 0);
  assert.match(fixedClock.stderr, /Fixed clock is preview-only/);
  const run = spawnSync(process.execPath, [join(here, 'build.mjs'), temp, out, '--release'], {
    encoding: 'utf8',
  });
  assert.equal(run.status, 0, run.stderr);
  const report = JSON.parse(await readFile(out + '.diagnostics.json', 'utf8'));
  assert.equal(report.mode, '--release');
  assert.deepEqual(report.diagnostics, []);
  assert.deepEqual(
    report.hints.map((h) => [h.file, h.line, h.feature, h.fallback]),
    [
      ['src/style.css', 1, '-webkit-font-smoothing', 'platform-default'],
      ['src/style.css', 1, 'will-change', 'platform-default'],
    ],
  );
  const files = await readdir(temp);
  assert(files.includes('clean.ncpkg'));
  assert(!files.some((path) => path.includes('staging-')));
});

test('inline text is transformed and grouped without a flex gap per expression', () => {
  const messages = [];
  let receive;
  const handle = registerHostReactView(
    {
      onDidReceiveMessage(_, fn) {
        receive = fn;
        return { dispose() {} };
      },
      postMessage(_, message) {
        messages.push(message);
      },
    },
    'page',
    () =>
      createElement('div', { className: 'counter' }, 'count ', 5, ' s', createElement('span', null, 'more')),
    compileRules('.counter { display:flex; gap:6px; text-transform:uppercase }', 'counter.css', []),
  );
  try {
    receive({ kind: 'host-ui.open', instanceId: 'counter' });
    const row = messages.at(-1).ops[0].node;
    assert.equal(row.children.length, 2);
    assert.deepEqual(
      row.children.map((child) => child.children[0].text),
      ['COUNT 5 S', 'MORE'],
    );
  } finally {
    receive({ kind: 'host-ui.close', instanceId: 'counter' });
    handle.dispose();
  }
});

test('popover forwards trigger and cursor geometry and dismisses through its own view', () => {
  const messages = [];
  let receive;
  let dismissals = 0;
  const handle = registerHostReactView(
    {
      onDidReceiveMessage(_, fn) {
        receive = fn;
        return { dispose() {} };
      },
      postMessage(_, message) {
        messages.push(message);
      },
    },
    'page',
    () =>
      createElement(
        'div',
        null,
        createElement('button', { id: 'show-menu' }, 'Tools'),
        createElement(
          PluginPopover,
          {
            anchor: 'show-menu',
            open: true,
            width: 210,
            maxHeight: 310,
            onClose: () => dismissals++,
          },
          createElement('span', null, 'History'),
        ),
        createElement(
          PluginPopover,
          {
            anchorX: 0,
            anchorY: 15,
            open: true,
            onClose: assert.fail,
          },
          createElement('span', null, 'Cursor'),
        ),
      ),
    [],
  );
  const instanceId = 'popover';
  try {
    receive({ kind: 'host-ui.open', instanceId });
    const [button, menu, cursor] = messages.at(-1).ops[0].node.children;
    assert.equal(button.props.anchorId, 'show-menu');
    assert.equal(menu.kind, 'Popover');
    assert.equal(menu.props.anchor, button.props.anchorId);
    assert.equal(menu.props.width, 210);
    assert.equal(menu.props.maxHeight, 310);
    assert.equal(cursor.props.anchorX, 0);
    assert.equal(cursor.props.anchorY, 15);
    const event = { type: 'dismiss', nodeId: menu.id, eventId: 1 };
    receive({ kind: 'host-ui.event', instanceId, event });
    assert.equal(dismissals, 1);
    receive({ kind: 'host-ui.close', instanceId });
    receive({ kind: 'host-ui.event', instanceId, event: { ...event, eventId: 2 } });
    assert.equal(dismissals, 1);
  } finally {
    handle.dispose();
  }
});

test('render failure unmounts the view without sending exception details or keeping the old listener', async (t) => {
  const { bindEnvironment } = await import('./runtime.mjs');
  const { unavailable } = await import('./render-error.mjs');
  const Missing = unavailable('Example');
  const received = [];
  let dispatch;
  let active = 0;
  const views = {
    onDidReceiveMessage(_, fn) {
      dispatch = fn;
      return { dispose() { dispatch = null; } };
    },
    postMessage(_, msg) { received.push(msg); },
  };
  bindEnvironment(views, {
    onDidChange() {
      active++;
      return { dispose() { active--; } };
    },
  });
  let failure = false;
  function Probe() {
    const [opened, set] = useState(false);
    if (!opened) return jsx('button', { onClick: () => set(true), children: 'Open' });
    if (failure) throw new Error('private data');
    return jsx(Missing, { value: 'private data' });
  }
  const calls = t.mock.method(console, 'error', () => {});
  const handle = registerHostReactView(views, 'probe', Probe);
  t.after(() => handle.dispose());
  for (const error of ['Unsupported source preview component: Example', 'Plugin view could not be rendered.']) {
    received.length = 0;
    dispatch({ kind: 'host-ui.open', instanceId: 'view' });
    assert.equal(active, 1);
    const nodeId = received[0].ops[0].node.id;
    dispatch({ kind: 'host-ui.event', instanceId: 'view', event: { type: 'click', eventId: 1, nodeId } });
    assert.equal(active, 0);
    const text = JSON.stringify(received);
    assert(!text.includes('private data'));
    assert(text.includes(error));
    dispatch({ kind: 'host-ui.close', instanceId: 'view' });
    failure = true;
  }
  assert.equal(calls.mock.callCount(), 2);
});

test('portals inherit the theme but isolate descendants, click events and container queries', async () => {
  const messages = [];
  const calls = [];
  let receive;
  const handle = registerHostReactView(
    {
      onDidReceiveMessage(_, fn) {
        receive = fn;
        return { dispose() { receive = undefined; } };
      },
      postMessage(_, message) { messages.push(message); },
    },
    'portal',
    () => jsx('div', {
      className: 'parent', onClick: () => calls.push('parent'),
      children: jsx(PluginPopover, {
        open: true, anchorX: 3, anchorY: 4, width: 220, onClose: assert.fail,
        children: [
          jsx('button', { className: 'item', children: 'Open', onClick: () => calls.push('item') }, 'item'),
          jsx(PluginPopover, { open: true, anchorX: 5, anchorY: 6, children: 'Nested' }, 'nested'),
        ],
      }),
    }),
    compileRules(`
      .parent { --plugin-private: #ff0000; }
      .parent .item { padding-left: 88px; }
      .item { padding-left: 4px; background: var(--plugin-private, #aabbcc); color: hsl(var(--primary)); }
      @container (max-width: 250px) { .item { padding-right: 8px; } }
    `, 'portal.css', []),
  );
  const instanceId = 'floating';
  try {
    receive({ kind: 'host-ui.open', instanceId });
    const panel = messages[0].ops[0].node.children[0];
    const wrapper = panel.children[0];
    assert.equal(wrapper.children.length, 1);
    const item = wrapper.children[0];
    assert.equal(item.props.layout.pl, 4);
    assert.equal(item.props.layout.backgroundRgba, 0xaabbccff);
    assert.ok(item.children[0].children[0].props.colorRgba);
    const fire = event => receive({ kind: 'host-ui.event', instanceId, event });
    fire({ type: 'click', nodeId: item.id, eventId: 1 });
    assert.deepEqual(calls, ['item']);
    fire({ type: 'measure', nodeId: 'root', eventId: 2,
      measurements: [{ nodeId: wrapper.id, left: 3, top: 6, width: 218, height: 38 }] });
    await new Promise(resolve => setImmediate(resolve));
    assert.ok(messages.flatMap(m => m.ops).some(op =>
      op.nodeId === item.id && op.props?.layout?.pr === 8));
  } finally {
    handle.dispose();
  }
});

test('React anchors stay short across long host identities, rerenders and repeated remounts', () => {
  let receive, latest, live = 0;
  function Page() {
    const first = React.useId();
    const second = React.useId().replace(/[^a-zA-Z0-9_-]/g, '_');
    const [open, setOpen] = useState(false);
    useEffect(() => {
      live++;
      return () => { live--; };
    }, []);
    return createElement('section', null,
      createElement('button', {id: first}, 'Preview'),
      createElement('button', {id: second, onClick: () => setOpen(!open)}, 'Options'),
      createElement(PluginPopover, {open, anchor: second, onClose: () => setOpen(false)}, 'Settings'));
  }
  const handle = registerHostReactView({
    onDidReceiveMessage(_, fn) {receive = fn; return {dispose() {receive = undefined;}};},
    postMessage(_, update) {latest = update;},
  }, 'panel', Page);
  try {
    const peer = 'vault:other';
    receive({kind: 'host-ui.open', instanceId: peer});
    const peerId = latest.ops[0].node.children[0].props.anchorId;
    assert.match(peerId, /^[a-zA-Z0-9_-]{1,80}$/);
    for (let n = 0; n < 100; n++) {
      const instanceId = 'vault:' + 'ä'.repeat(100) + n;
      receive({kind: 'host-ui.open', instanceId});
      assert.equal(latest.instanceId, instanceId);
      const [first, second] = latest.ops[0].node.children;
      const id = second.props.anchorId;
      assert.match(id, /^[a-zA-Z0-9_-]{1,80}$/);
      assert.equal(new Set([id, first.props.anchorId, peerId]).size, 3);
      receive({kind: 'host-ui.event', instanceId, event: {type: 'click', nodeId: second.id, eventId: 1}});
      const popup = latest.ops.find(op => op.node?.kind === 'Popover');
      assert.equal(popup?.node.props.anchor, id);
      receive({kind: 'host-ui.close', instanceId});
      assert.equal(live, 1);
    }
  } finally {
    handle.dispose();
  }
  assert.equal(live, 0);
  assert.equal(receive, undefined);
});
