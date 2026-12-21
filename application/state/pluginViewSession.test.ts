import test from 'node:test';
import assert from 'node:assert/strict';
import type { HostDrawnViewMessage, HostDrawnViewOpenRequest } from '@netcatty/plugin-contract';
type Update = Extract<HostDrawnViewMessage, { kind: 'host-ui.update' | 'host-ui.v2.update' }> & { viewId: string };
import { PluginViewSessions } from './pluginViewSession';
function fixture() {
  let updates: (data: Update) => void = () => {}; let closed: (data: NetcattyPluginViewClosedEvent) => void = () => {};
  const opened: HostDrawnViewOpenRequest[] = []; const closes: string[] = []; const events: unknown[] = [];
  const bridge = { openHostDrawnPluginView: async (request: HostDrawnViewOpenRequest) => { opened.push(request); return { instanceId: request.instanceId }; },
    closeHostDrawnPluginView: async (id: string) => { closes.push(id); },
    onHostDrawnPluginViewUpdate: (listener: typeof updates) => { updates = listener; return () => {}; },
    onPluginViewClosed: (listener: typeof closed) => { closed = listener; return () => {}; },
    sendHostDrawnPluginViewEvent: async (id: string, event: unknown) => { events.push({ id, event }); } };
  return { bridge, opened, closes, events, update: (data: Update) => updates(data), close: (data: { instanceId: string }) => closed({ ...data, viewId: request.viewId, pluginId: 'com.example', reason: 'test' }) };
}
const request = { viewId: 'com.example.view', scopeId: 'window:one', context: {} };
test('a hidden view resumes its existing state and plugin instance', async () => {
  const f = fixture(); const store = new PluginViewSessions();
  const first = store.acquire('view', f.bridge, request); const id = f.opened[0].instanceId;
  f.update({ kind: 'host-ui.update', viewId: request.viewId, instanceId: id, sequence: 1, css: '', mutations: [[0, '~', { id: 'text', type: 3, data: 'kept' }, 0]] });
  first.release(); const next = store.acquire('view', f.bridge, request);
  assert.equal(next, first); assert.equal(f.opened.length, 1); assert.deepEqual(next.getSnapshot().tree.children[0], { id: 'text', type: 3, data: 'kept' });
  next.release(); store.dispose(); await Promise.resolve(); assert.equal(new Set(f.closes).size, 1);
});
test('host invalidation clears retained content and a reopen creates a new instance', () => {
  const f = fixture(); const store = new PluginViewSessions(); const old = store.acquire('view', f.bridge, request);
  f.close({ instanceId: f.opened[0].instanceId }); assert.equal(old.getSnapshot().error, true); assert.deepEqual(old.getSnapshot().tree.children, []);
  const next = store.acquire('view', f.bridge, request); assert.notEqual(old, next); store.dispose();
});
test('unacknowledged input is not overwritten by an older plugin update', () => {
  const f = fixture(); const store = new PluginViewSessions(); const view = store.acquire('view', f.bridge, request);
  view.send({ type: 'input', nodeId: 'field', value: 'latest' }); assert.equal(view.getSnapshot().settled, false);
  const base = { kind: 'host-ui.update' as const, viewId: request.viewId, instanceId: f.opened[0].instanceId, css: '', mutations: [] };
  f.update({ ...base, sequence: 1, acknowledgedEvent: 0 }); assert.equal(view.getSnapshot().settled, false);
  f.update({ ...base, sequence: 2, acknowledgedEvent: 1 }); assert.equal(view.getSnapshot().settled, true); store.dispose();
});
test('idle instances are evicted while active instances are never silently replaced', () => {
  const f = fixture(); const store = new PluginViewSessions(1); const first = store.acquire('one', f.bridge, request);
  assert.throws(() => store.acquire('two', f.bridge, request), /Too many/); first.release();
  const second = store.acquire('two', f.bridge, request); assert.notEqual(second, first); assert.equal(f.closes.length, 1); store.dispose();
});
test('cssUnchanged updates retain previously validated stylesheet and peek returns live session synchronously', () => {
  const f = fixture(); const store = new PluginViewSessions();
  assert.equal(store.peek('view'), null);
  const view = store.acquire('view', f.bridge, request); const id = f.opened[0].instanceId;
  assert.equal(store.peek('view'), view);
  f.update({ kind: 'host-ui.update', viewId: request.viewId, instanceId: id, sequence: 1, css: '.a{display:flex}', mutations: [] });
  assert.equal(view.getSnapshot().css, '.a{display:flex}');
  f.update({ kind: 'host-ui.update', viewId: request.viewId, instanceId: id, sequence: 2, css: '', cssUnchanged: true, mutations: [[0, '~', { id: 't', type: 3, data: 'hi' }, 0]] } as Update);
  assert.equal(view.getSnapshot().css, '.a{display:flex}');
  assert.deepEqual(view.getSnapshot().tree.children[0], { id: 't', type: 3, data: 'hi' });
  store.dispose();
});
test('empty first update holds loading briefly to prevent blank-frame flash then completes cleanly', async () => {
  const f = fixture(); const store = new PluginViewSessions();
  const view = store.acquire('empty-grace', f.bridge, request); const id = f.opened[0].instanceId;
  f.update({ kind: 'host-ui.update', viewId: request.viewId, instanceId: id, sequence: 1, css: '', mutations: [] });
  assert.equal(view.getSnapshot().loading, true, 'empty first update holds loading briefly');
  await new Promise((resolve) => setTimeout(resolve, 90));
  assert.equal(view.getSnapshot().loading, false, 'truly empty view finishes loading after grace window');
  store.dispose();
});
test('update and event failures warn concisely with error message before disposing without logging event payloads', async () => {
  const warns: unknown[][] = [];
  const originalWarn = console.warn;
  console.warn = (...args: unknown[]) => { warns.push(args); };
  try {
    const f1 = fixture();
    const store = new PluginViewSessions();
    const view1 = store.acquire('bad-seq', f1.bridge, request);
    f1.update({ kind: 'host-ui.update', viewId: request.viewId, instanceId: f1.opened[0].instanceId, sequence: 99, css: '', mutations: [] });
    assert.equal(view1.getSnapshot().error, true);
    assert.equal(warns.length, 1);
    assert.match(String(warns[0][0]), /Invalid plugin update order/);
    assert.ok(warns[0][1] instanceof Error);

    const f2 = fixture();
    f2.bridge.sendHostDrawnPluginViewEvent = async () => { throw new Error('IPC channel closed'); };
    const view2 = store.acquire('bad-send', f2.bridge, request);
    view2.send({ type: 'input', nodeId: 'field', value: 'secret@example.com' });
    await Promise.resolve();
    assert.equal(view2.getSnapshot().error, true);
    assert.equal(warns.length, 2);
    assert.match(String(warns[1][0]), /IPC channel closed/);
    assert.doesNotMatch(warns[1].map(String).join(' '), /secret@example\.com/);
    store.dispose();
  } finally {
    console.warn = originalWarn;
  }
});
test('recoverable duplicate node update applies as a move and publishes the new tree without warning', () => {
  const warns: unknown[][] = [];
  const originalWarn = console.warn;
  console.warn = (...args: unknown[]) => { warns.push(args); };
  try {
    const f = fixture();
    const store = new PluginViewSessions();
    const view = store.acquire('dup-move', f.bridge, request);
    const id = f.opened[0].instanceId;
    const initialNode = {
      id: 'row-1',
      type: 1 as const,
      element: 'div',
      attributes: { class: 'row' },
      children: [{ id: 'cell-1', type: 3 as const, data: 'alpha' }],
    };
    f.update({ kind: 'host-ui.update', viewId: request.viewId, instanceId: id, sequence: 1, css: '.row{display:flex}', mutations: [[0, '~', initialNode, 0]] });
    assert.equal(view.getSnapshot().loading, false);
    assert.equal(view.getSnapshot().error, false);
    assert.deepEqual(view.getSnapshot().tree.children, [initialNode]);

    // Re-inserting an existing node (or wrapping it in a new parent without a remove)
    // is normalized as a move and published immediately with zero warnings.
    const movedNode = {
      id: 'group-1',
      type: 1 as const,
      element: 'section',
      attributes: { class: 'sorted' },
      children: [{
        id: 'row-1',
        type: 1 as const,
        element: 'div',
        attributes: { class: 'row' },
        children: [{ id: 'cell-1', type: 3 as const, data: 'alpha' }],
      }],
    };
    f.update({
      kind: 'host-ui.update',
      viewId: request.viewId,
      instanceId: id,
      sequence: 2,
      css: '.sorted{color:blue}',
      mutations: [[0, '~', movedNode, 1]],
    } as Update);
    assert.equal(warns.length, 0);
    assert.equal(view.getSnapshot().error, false);
    assert.equal(view.getSnapshot().css.includes('blue'), true);
    assert.deepEqual(view.getSnapshot().tree.children, [movedNode]);
    assert.equal(f.closes.length, 0);
    assert.equal(store.peek('dup-move'), view);

    // A subsequent incremental update applies cleanly against the moved nodes.
    f.update({
      kind: 'host-ui.update',
      viewId: request.viewId,
      instanceId: id,
      sequence: 3,
      css: '',
      cssUnchanged: true,
      mutations: [
        [2, 'cell-1', 'beta'],
        [0, '~', { id: 'row-2', type: 3, data: 'second' }, 1],
      ],
    } as Update);
    assert.equal(warns.length, 0);
    assert.equal(view.getSnapshot().error, false);
    assert.deepEqual(view.getSnapshot().tree.children, [
      {
        ...movedNode,
        children: [{ ...initialNode, children: [{ id: 'cell-1', type: 3, data: 'beta' }] }],
      },
      { id: 'row-2', type: 3, data: 'second' },
    ]);

    // Forbidden mutations still dispose the session.
    f.update({
      kind: 'host-ui.update',
      viewId: request.viewId,
      instanceId: id,
      sequence: 4,
      css: '',
      cssUnchanged: true,
      mutations: [[3, 'row-1', 'onclick', 'attack()']],
    } as Update);
    assert.equal(view.getSnapshot().error, true);
    assert.deepEqual(view.getSnapshot().tree.children, []);
    store.dispose();
  } finally {
    console.warn = originalWarn;
  }
});

test('unrecoverable duplicate node update warns without failing the session and accepts subsequent valid updates', () => {
  const warns: unknown[][] = [];
  const originalWarn = console.warn;
  console.warn = (...args: unknown[]) => { warns.push(args); };
  try {
    const f = fixture();
    const store = new PluginViewSessions();
    const view = store.acquire('dup-recovery', f.bridge, request);
    const id = f.opened[0].instanceId;
    const initialNode = {
      id: 'row-1',
      type: 1 as const,
      element: 'div',
      attributes: { class: 'row' },
      children: [{ id: 'cell-1', type: 3 as const, data: 'alpha' }],
    };
    f.update({ kind: 'host-ui.update', viewId: request.viewId, instanceId: id, sequence: 1, css: '.row{display:flex}', mutations: [[0, '~', initialNode, 0]] });
    assert.equal(view.getSnapshot().loading, false);
    assert.equal(view.getSnapshot().error, false);
    assert.deepEqual(view.getSnapshot().tree.children, [initialNode]);

    // Self-nesting cycle cannot be rewritten as a move; last-resort fallback preserves last good tree.
    f.update({
      kind: 'host-ui.update',
      viewId: request.viewId,
      instanceId: id,
      sequence: 2,
      css: '',
      cssUnchanged: true,
      mutations: [[0, 'row-1', { id: 'row-1', type: 1, element: 'div', attributes: {}, children: [] }, 0]],
    } as Update);
    assert.equal(warns.length, 1);
    assert.match(String(warns[0][0]), /Duplicate view node/);
    assert.equal(view.getSnapshot().error, false);
    assert.deepEqual(view.getSnapshot().tree.children, [initialNode]);
    assert.equal(f.closes.length, 0);
    assert.equal(store.peek('dup-recovery'), view);

    f.update({
      kind: 'host-ui.update',
      viewId: request.viewId,
      instanceId: id,
      sequence: 3,
      css: '',
      cssUnchanged: true,
      mutations: [
        [2, 'cell-1', 'beta'],
        [0, '~', { id: 'row-2', type: 3, data: 'second' }, 1],
      ],
    } as Update);
    assert.equal(view.getSnapshot().error, false);
    assert.deepEqual(view.getSnapshot().tree.children, [
      { ...initialNode, children: [{ id: 'cell-1', type: 3, data: 'beta' }] },
      { id: 'row-2', type: 3, data: 'second' },
    ]);

    f.update({
      kind: 'host-ui.update',
      viewId: request.viewId,
      instanceId: id,
      sequence: 4,
      css: '',
      cssUnchanged: true,
      mutations: [[3, 'row-1', 'onclick', 'attack()']],
    } as Update);
    assert.equal(view.getSnapshot().error, true);
    assert.deepEqual(view.getSnapshot().tree.children, []);
    store.dispose();
  } finally {
    console.warn = originalWarn;
  }
});

test('pending CSS from a rejected unrecoverable duplicate update is published on the next accepted update', () => {
  const originalWarn = console.warn;
  console.warn = () => {};
  try {
    const f = fixture();
    const store = new PluginViewSessions();
    const view = store.acquire('css-pending', f.bridge, request);
    const id = f.opened[0].instanceId;
    const node = { id: 'row-1', type: 1 as const, element: 'div', attributes: { class: 'row' }, children: [] };
    f.update({ kind: 'host-ui.update', viewId: request.viewId, instanceId: id, sequence: 1, css: '.row{color:red}', mutations: [[0, '~', node, 0]] });
    assert.equal(view.getSnapshot().css.includes('red'), true);
    f.update({
      kind: 'host-ui.update',
      viewId: request.viewId,
      instanceId: id,
      sequence: 2,
      css: '.row{color:blue}',
      mutations: [[0, 'row-1', { id: 'row-1', type: 1, element: 'span', attributes: {}, children: [] }, 0]],
    } as Update);
    assert.equal(view.getSnapshot().error, false);
    assert.equal(view.getSnapshot().css.includes('red'), true, 'rejected update does not publish CSS immediately');
    f.update({
      kind: 'host-ui.update',
      viewId: request.viewId,
      instanceId: id,
      sequence: 3,
      css: '',
      cssUnchanged: true,
      mutations: [[3, 'row-1', 'class', 'ready']],
    } as Update);
    assert.equal(view.getSnapshot().error, false);
    assert.equal(view.getSnapshot().css.includes('blue'), true, 'next accepted update publishes the stashed CSS');
    store.dispose();
  } finally {
    console.warn = originalWarn;
  }
});

test('explicit CSS matching the last committed value supersedes pending CSS', () => {
  const originalWarn = console.warn;
  console.warn = () => {};
  try {
    const f = fixture();
    const store = new PluginViewSessions();
    const view = store.acquire('css-supersede', f.bridge, request);
    const id = f.opened[0].instanceId;
    const node = { id: 'row-1', type: 1 as const, element: 'div', attributes: { class: 'row' }, children: [] };
    f.update({ kind: 'host-ui.update', viewId: request.viewId, instanceId: id, sequence: 1, css: '.row{color:red}', mutations: [[0, '~', node, 0]] });
    f.update({
      kind: 'host-ui.update',
      viewId: request.viewId,
      instanceId: id,
      sequence: 2,
      css: '.row{color:blue}',
      mutations: [[0, 'row-1', { id: 'row-1', type: 1, element: 'span', attributes: {}, children: [] }, 0]],
    } as Update);
    assert.equal(view.getSnapshot().css.includes('red'), true);
    f.update({
      kind: 'host-ui.update',
      viewId: request.viewId,
      instanceId: id,
      sequence: 3,
      css: '.row{color:red}',
      mutations: [[3, 'row-1', 'class', 'ready']],
    } as Update);
    assert.equal(view.getSnapshot().error, false);
    assert.equal(view.getSnapshot().css.includes('blue'), false);
    assert.equal(view.getSnapshot().css.includes('red'), true, 'explicit red supersedes pending blue');
    f.update({
      kind: 'host-ui.update',
      viewId: request.viewId,
      instanceId: id,
      sequence: 4,
      css: '',
      cssUnchanged: true,
      mutations: [[3, 'row-1', 'class', 'again']],
    } as Update);
    assert.equal(view.getSnapshot().css.includes('red'), true);
    assert.equal(view.getSnapshot().css.includes('blue'), false);
    store.dispose();
  } finally {
    console.warn = originalWarn;
  }
});

test('omitted css preserves previous stylesheet and apply failures emit diagnostics', () => {
  const originalWarn = console.warn;
  console.warn = () => {};
  try {
    const f = fixture();
    const diagnostics: Array<{ source?: string; message: string; extra?: Record<string, unknown> }> = [];
    const bridgeWithDiag = {
      ...f.bridge,
      logDiagnostic: async (payload: { source?: string; message: string; extra?: Record<string, unknown> }) => {
        diagnostics.push(payload);
        return { success: true };
      },
    };
    const store = new PluginViewSessions();
    const view = store.acquire('diag-test', bridgeWithDiag, request);
    const id = f.opened[0].instanceId;
    const node = { id: 'n1', type: 1 as const, element: 'div', attributes: {}, children: [] };
    f.update({ kind: 'host-ui.update', viewId: request.viewId, instanceId: id, sequence: 1, css: '.n{display:flex}', mutations: [[0, '~', node, 0]] });
    f.update({ kind: 'host-ui.update', viewId: request.viewId, instanceId: id, sequence: 2, mutations: [[3, 'n1', 'class', 'n']] });
    assert.equal(view.getSnapshot().css.includes('display:flex'), true);
    assert.equal(view.getSnapshot().error, false);

    // Duplicate-node recoverable errors should emit at most one diagnostic per session.
    f.update({ kind: 'host-ui.update', viewId: request.viewId, instanceId: id, sequence: 3, mutations: [[0, 'n1', { id: 'n1', type: 1, element: 'span', attributes: {}, children: [] }, 0]] } as Update);
    f.update({ kind: 'host-ui.update', viewId: request.viewId, instanceId: id, sequence: 4, mutations: [[0, 'n1', { id: 'n1', type: 1, element: 'span', attributes: {}, children: [] }, 0]] } as Update);
    assert.equal(diagnostics.length, 1);
    assert.equal(diagnostics[0].extra?.kind, 'duplicate-node-update');

    // Trigger an out-of-order sequence failure and verify diagnostic is logged.
    f.update({ kind: 'host-ui.update', viewId: request.viewId, instanceId: id, sequence: 99, mutations: [] });
    assert.equal(view.getSnapshot().error, true);
    assert.equal(diagnostics.length, 2);
    assert.equal(diagnostics[1].source, 'plugin-view');
    assert.match(diagnostics[1].message, /Invalid plugin update order/);
    store.dispose();
  } finally {
    console.warn = originalWarn;
  }
});

test('semantic views retain the last committed values and reject stale acknowledgements', () => {
  const f = fixture();
  const store = new PluginViewSessions();
  const session = store.acquire('view', f.bridge, request);
  const base = { kind: 'host-ui.v2.update' as const, instanceId: f.opened[0].instanceId, viewId: request.viewId };
  f.update({ ...base, sequence: 1, ops: [{ op: 'insert', parentId: '~', index: 0,
    node: { id: 'row', kind: 'Stack', props: {}, children: [
      { id: 'name', kind: 'Input', props: { value: '' }, events: ['change'] },
      { id: 'label', kind: 'text', text: 'Caption' },
    ] } }] });
  const before = session.getSnapshot();
  session.send({ type: 'input', nodeId: 'name', value: '中' });
  session.send({ type: 'input', nodeId: 'name', value: '中文' });
  f.update({ ...base, sequence: 2, acknowledgedEvent: 1, ops: [
    { op: 'replaceProps', nodeId: 'name', props: { value: '中' }, events: ['change'] },
  ] });
  assert.equal(session.getSnapshot().settled, false);
  f.update({ ...base, sequence: 3, acknowledgedEvent: 2, ops: [
    { op: 'replaceProps', nodeId: 'name', props: { value: '中文' }, events: ['change'] },
    { op: 'remove', parentId: 'row', index: 1 },
  ] });
  assert.equal(session.getSnapshot().settled, true);
  const title = before.semantic?.[0];
  assert.ok(title && title.kind !== 'text' && title.children?.length === 2);
  const next = session.getSnapshot().semantic?.[0];
  assert.ok(next && next.kind !== 'text' && next.children?.length === 1);
  const field = next.children[0];
  assert.ok(field.kind !== 'text' && field.props.value === '中文');
  store.dispose();
});
