// Installed V1 source + the Electron V1 tree validator. No live Vault or network.
import assert from 'node:assert/strict';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import path from 'node:path';
import { mock } from 'node:test';
import { parseArgs } from 'node:util';
import { createFleet, epoch } from './fleet.mjs';

const gpui = path.resolve(import.meta.dirname, '../../..');
const { values } = parseArgs({
  options: {
    theme: { type: 'string', default: 'dark' },
    locale: { type: 'string', default: 'en' },
    source: { type: 'string', default: path.join(gpui, 'target/v1-design/monitor') },
    out: { type: 'string' },
    rounds: { type: 'string', default: '100' },
    panels: { type: 'boolean', default: false },
    search: { type: 'string' },
    rules: { type: 'string' },
  },
});
const { theme, locale } = values;
const rounds = Number(values.rounds);
assert.ok(['dark', 'light'].includes(theme) && ['en', 'zh-CN'].includes(locale));
assert.ok(Number.isSafeInteger(rounds) && rounds >= 1);
const source = path.resolve(values.source);
const out = path.resolve(values.out ?? path.join(source, 'dist/react-main'));
const reportFile = path.join(
  path.dirname(out),
  values.out ? path.basename(out) + '-run.json' : 'monitor-run.json',
);
const host = createRequire(
  path.resolve(process.env.NETCATTY_HOST_ROOT ?? path.join(gpui, '../netcatty'), 'package.json'),
);
const plugin = createRequire(path.join(source, 'package.json'));
assert.equal(plugin('./package.json').version, '0.2.6');
const { JSDOM } = host('jsdom');
const { build } = host('esbuild');
const { validatePluginRemoteTree, validatePluginMutationBatch } = host('./domain/pluginRemoteTreePolicy.cjs');
await mkdir(out, { recursive: true });
process.env.TZ = 'UTC';
const dom = new JSDOM('<!doctype html><body></body>', {
  url: 'https://synthetic.invalid',
  pretendToBeVisual: true,
});
for (const key of [
  'window',
  'document',
  'navigator',
  'HTMLElement',
  'Element',
  'HTMLInputElement',
  'HTMLTextAreaElement',
  'HTMLSelectElement',
  'HTMLFormElement',
  'Node',
  'MutationObserver',
  'Event',
  'MouseEvent',
  'WheelEvent',
  'KeyboardEvent',
  'CustomEvent',
  'FocusEvent',
  'CompositionEvent',
])
  Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: dom.window[key] });
globalThis.IS_REACT_ACT_ENVIRONMENT = true;
const { act } = plugin('react');
await mkdir(path.join(gpui, 'target'), { recursive: true });
const tmp = await mkdtemp(path.join(gpui, 'target/monitor-replay-'));
const bundle = path.join(tmp, 'plugin.cjs');
const viewId = 'com.binaricat.netcatty-monitor.workbench';
const fleet = createFleet();
const steps = [];
const snapshots = [];
// Keep counts, not references to closed pages or their listeners.
const inputSetter = () => Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
const initialSetter = inputSetter();
let observers = 0;
globalThis.MutationObserver = class extends dom.window.MutationObserver {
  #active = false;
  observe(...args) {
    super.observe(...args);
    if (!this.#active) ++observers;
    this.#active = true;
  }
  disconnect() {
    super.disconnect();
    if (this.#active) --observers;
    this.#active = false;
  }
};
const timers = new Set();
function trackTimers() {
  for (const kind of ['Timeout', 'Interval']) {
    const start = globalThis['set' + kind];
    const stop = globalThis['clear' + kind];
    globalThis['set' + kind] = (fn, ...args) => {
      const id = start(
        (...params) => {
          if (kind === 'Timeout') timers.delete(id);
          fn(...params);
        },
        ...args,
      );
      timers.add(id);
      return id;
    };
    globalThis['clear' + kind] = (id) => {
      timers.delete(id);
      stop(id);
    };
  }
}
let clearedTestMeasures = 0;
const heap = [];
let closedRoots = [];
let collectedRoots = 0;
async function checkCollection(round) {
  await new Promise((resolve) => setImmediate(resolve));
  globalThis.gc();
  // React DOM 19.2.4 keeps rootWithNestedUpdates and rootWithPassiveNestedUpdates.
  // Account for those two detached containers, but never allow any mounted UI to remain.
  closedRoots = closedRoots.filter((ref) => {
    const container = ref.deref();
    if (!container) return false;
    assert.equal(container.isConnected, false);
    assert.equal(container.textContent, '');
    assert.equal(container.firstElementChild?.childElementCount ?? 0, 0);
    return true;
  });
  assert.ok(closedRoots.length <= 2, 'more detached containers retained than React tracking slots');
  collectedRoots = round - closedRoots.length;
  heap.push({ round, bytes: process.memoryUsage().heapUsed, detachedContainers: closedRoots.length });
}
const environments = new Set();
const receivers = new Set();
const storage = new Map();
const subscriptions = [];
let instanceId;
let tree;
let maxBytes = 0;
let maxNodes = 0;
let batches = 0;
let failure;
function record(action, detail) {
  steps.push({ time: Date.now() - epoch, action, detail });
}
function nodes() {
  const items = [];
  function visit(n) {
    items.push(n);
    n.children?.forEach(visit);
  }
  tree.children.forEach(visit);
  return items;
}
const text = (node) => (node.type === 3 ? node.data : (node.children ?? []).map(text).join(''));
const buttons = () => nodes().filter((n) => n.element === 'button');
const button = (value) => buttons().find((n) => text(n).trim() === value || n.attributes?.title === value);
const hasClass = (n, name) => n.attributes?.class?.split(/\s+/).includes(name);
function listen(set, listener) {
  set.add(listener);
  return { dispose: () => set.delete(listener) };
}
const context = {
  vault: fleet.vault,
  logger: {
    warn: (...args) => {
      failure = new Error(JSON.stringify(args));
    },
  },
  environment: { locale, theme, onDidChange: (fn) => listen(environments, fn) },
  storage: {
    get: async (k) => structuredClone(storage.get(k)),
    set: async (k, v) => {
      storage.set(k, structuredClone(v));
    },
  },
  subscriptions: { add: (d) => subscriptions.push(d) },
  views: {
    onDidReceiveMessage(id, fn) {
      assert.equal(id, viewId);
      return listen(receivers, fn);
    },
    setBadge: async () => {},
    postMessage(id, msg) {
      try {
        assert.equal(id, viewId);
        assert.equal(msg.instanceId, instanceId);
        assert.equal(msg.kind, 'host-ui.update');
        const bytes = Buffer.byteLength(JSON.stringify(msg));
        maxBytes = Math.max(maxBytes, bytes);
        assert.ok(bytes <= 131072, 'Frame too large: ' + bytes);
        validatePluginMutationBatch(msg.mutations);
        batches++;
        for (const [kind, key, arg, index] of msg.mutations) {
          const target = key === '~' ? tree : nodes().find((n) => n.id === key);
          assert.ok(target, 'Missing mutation target ' + key);
          if (kind === 0) target.children.splice(index, 0, structuredClone(arg));
          else if (kind === 1) target.children.splice(arg, 1);
          else if (kind === 2) target.data = arg;
          else if (index === null) delete target.attributes[arg];
          else target.attributes[arg] = index;
        }
        validatePluginRemoteTree(tree);
        maxNodes = Math.max(maxNodes, nodes().length);
      } catch (e) {
        failure ??= e;
      }
    },
  },
};
function receive(kind, data = {}) {
  for (const f of receivers) f({ kind, instanceId, ...data });
}
async function flush(fn) {
  await act(async () => {
    await fn?.();
    await new Promise((r) => setImmediate(r));
  });
  if (failure) throw failure;
}
async function advance(ms) {
  await flush(() => mock.timers.tick(ms));
  await flush(() => mock.timers.tick(0));
}
async function click(label, target = button(label)) {
  assert.ok(
    target,
    'Missing ' +
      label +
      ' in ' +
      buttons()
        .map((n) => text(n).slice(0, 45))
        .join(', '),
  );
  assert.ok(!Object.hasOwn(target.attributes ?? {}, 'disabled'));
  record('click', { label, nodeId: target.id });
  await flush(() => receive('host-ui.event', { event: { type: 'click', nodeId: target.id } }));
  await advance(0);
}
async function snapshot(name, expected) {
  assert.ok(
    text(tree).includes(expected) ||
      nodes().some((n) => JSON.stringify(n.attributes ?? {}).includes(expected)),
    'Missing ' + expected + ' in ' + name + ' ' + text(tree).slice(0, 600),
  );
  snapshots.push(name);
  record('snapshot', name);
  await writeFile(path.join(out, name + '.json'), JSON.stringify(tree, null, 2));
}
async function open(i) {
  instanceId = 'monitor-' + i;
  tree = { children: [] };
  await flush(() => receive('host-ui.open', { stateScope: viewId }));
  await advance(0);
  assert.equal(environments.size, 1);
  assert.ok(observers > 0 && timers.size > 0);
  assert.notEqual(inputSetter(), initialSetter);
}
async function close() {
  if (globalThis.gc) closedRoots.push(new WeakRef(document.body.firstElementChild));
  await flush(() => receive('host-ui.close'));
  assert.equal(timers.size, 0, 'active timers after unmount');
  assert.equal(observers, 0, 'active DOM observers after unmount');
  assert.equal(inputSetter(), initialSetter);
  const before = [batches, fleet.requestCount];
  await advance(15000);
  assert.deepEqual([batches, fleet.requestCount], before);
  assert.equal(environments.size, 0);
  assert.equal(document.body.childElementCount, 0);
  tree = null;
  // React development profiling retains props in Node's User Timing buffer.
  // Drain only the test process's measurements before looking for leaked pages.
  clearedTestMeasures += performance.getEntriesByType('measure').length;
  performance.clearMeasures();
  performance.clearMarks();
}
try {
  await build({
    absWorkingDir: source,
    stdin: {
      contents: "export {default} from './src/index.tsx';export {createTranslator} from './src/domain/i18n';",
      resolveDir: source,
    },
    outfile: bundle,
    bundle: true,
    platform: 'node',
    format: 'cjs',
    loader: { '.css': 'text' },
    plugins: [
      {
        name: 'react',
        setup(b) {
          b.onResolve({ filter: /^react(?:-dom)?(?:\/.*)?$/ }, (args) => ({
            path: plugin.resolve(args.path),
            external: true,
          }));
        },
      },
    ],
  });
  mock.timers.enable({ apis: ['Date', 'setTimeout', 'setInterval'], now: epoch });
  trackTimers();
  const api = plugin(bundle);
  const t = api.createTranslator(locale);
  await flush(() => api.default.activate(context));
  record('open', viewId);
  await open(0);
  const search = values.search && (await import('./search-active.mjs')).activeSearch({
    host, viewId, instanceId, nodes, flush, receive, record, advance, theme, locale,
    events: values.search,
  });
  await snapshot('01-welcome', t('selectHosts'));
  if (search) await search('01-welcome');
  await click(t('newPanel'));
  await snapshot('02-new-panel', t('panelName'));
  await click(t('cancel'));
  if (values.panels) {
    const { replayPanels } = await import('./panels.mjs');
    await replayPanels({
      t, nodes, text, button, hasClass, click, snapshot, advance, storage, context, record,
      async input(nodeId, value) {
        record('input', { nodeId, value });
        await flush(() => receive('host-ui.event', { event: { type: 'input', nodeId, value } }));
        await advance(0);
      },
    });
  }
  await click(
    t('selectHosts'),
    buttons().find((n) => text(n).includes(t('selectHosts'))),
  );
  assert.deepEqual(fleet.samples, [1, 1, 1]);
  await advance(4999);
  assert.deepEqual(fleet.samples, [1, 1, 1]);
  await advance(1);
  assert.deepEqual(fleet.samples, [2, 2, 2]);
  for (let i = 0; i < 4; i++) await advance(5000);
  record('autoRefresh', [...fleet.samples]);
  await snapshot('03-cards', 'api-east');
  await click(t('viewTable'));
  await snapshot('04-table', 'queue-west');
  await click(t('viewCompare'));
  const charts = nodes().filter((n) => n.attributes?.['data-plugin-widget'] === 'metric-chart');
  assert.equal(charts.length, 5);
  const cpu = JSON.parse(charts[0].attributes['data-plugin-widget-props']).series;
  assert.equal(cpu.length, 3);
  for (const line of cpu.slice(0, 2)) {
    assert.equal(line.points.length, 6);
    assert.notEqual(line.points[1].value, line.points[2].value);
  }
  await snapshot('05-compare', 'desktop');
  await click(t('viewWallboard'));
  await snapshot('06-wallboard', 'api-east');
  await click(
    'api-east',
    buttons().find((n) => hasClass(n, 'nm-wall-title-btn') && text(n).includes('api-east')),
  );
  await snapshot('07-detail', t('tabProcesses'));
  await click(t('customizeWidgets'));
  assert.ok(nodes().some((n) => hasClass(n, 'nm-popover-menu')));
  await snapshot('08-widgets', t('tabProcesses'));
  await click(t('customizeWidgets'));
  for (const [key, page, expected] of [
    ['tabProcesses', '09-processes', 'sshd'],
    ['tabServices', '10-services', 'sshd'],
    ['tabNetwork', '11-network', '22'],
    ['tabHealthChecks', '12-health', t('tabHealthChecks')],
    ['tabAlerts', '13-alerts', t('tabAlerts')],
  ]) {
    await click(
      t(key),
      buttons().find((n) => n.attributes?.role === 'tab' && text(n).trim() === t(key)),
    );
    await snapshot(page, expected);
    if (values.rules && page === '13-alerts') {
      const { replayRules } = await import('./alert-rules-active.mjs');
      await replayRules({ t, nodes, buttons, text, click, advance, storage, flush, receive, snapshot,
        trace: values.rules, locale, theme, out });
    }
    if (search && ['09-processes', '10-services', '11-network'].includes(page)) {
      await search(page, async () => {
        await click('api-east', buttons().find(n => hasClass(n, 'nm-wall-title-btn') && text(n).includes('api-east')));
        if (!nodes().some(n => n.attributes?.type === 'search')) {
          await click(t(key), buttons().find(n => n.attributes?.role === 'tab' && text(n).trim() === t(key)));
        }
      });
    }
  }
  await click(
    t('backToFleet'),
    buttons().find((n) => text(n).includes(t('backToFleet'))),
  );
  await click(t('viewGrid'));
  await click(t('stopMonitoring'));
  const stopped = [...fleet.samples];
  await advance(15000);
  assert.deepEqual(fleet.samples, stopped);
  await snapshot('14-paused', t('startMonitoring'));
  await click(t('startMonitoring'));
  assert.deepEqual(
    fleet.samples,
    stopped.map((v) => v + 1),
  );
  await click(t('refreshNow'));
  assert.deepEqual(
    fleet.samples,
    stopped.map((v) => v + 2),
  );
  await snapshot('15-resumed', t('stopMonitoring'));
  record('close', viewId);
  await close();
  for (let i = 1; i < rounds; i++) {
    const before = [...fleet.samples];
    await open(i);
    assert.deepEqual(
      fleet.samples,
      before.map((v) => v + 1),
    );
    await close();
    if (globalThis.gc && (i + 1) % 10 === 0) {
      await checkCollection(i + 1);
    }
  }
  await flush(() =>
    subscriptions
      .splice(0)
      .reverse()
      .forEach((s) => s.dispose()),
  );
  if (globalThis.gc && heap.at(-1)?.round !== rounds) await checkCollection(rounds);
  assert.equal(receivers.size, 0);
  assert.ok(!fleet.requests.has('unknown'));
  const result = {
    theme,
    locale,
    epoch,
    rounds,
    heap,
    collectedRoots: globalThis.gc ? collectedRoots : null,
    afterClose: { timers: timers.size, observers, receivers: receivers.size, environment: environments.size },
    snapshots,
    steps,
    requests: [...fleet.requests],
    requestCount: fleet.requestCount,
    clearedTestMeasures,
    maxBytes,
    maxNodes,
    batches,
  };
  await writeFile(reportFile, JSON.stringify(result, null, 2));
  console.log(JSON.stringify({ rounds, snapshots: snapshots.length, maxBytes, maxNodes, batches }));
} finally {
  mock.timers.reset();
  dom.window.close();
  await rm(tmp, { recursive: true, force: true });
}
