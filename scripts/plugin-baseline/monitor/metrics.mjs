// First run panels.sh --cards, then pass its isolated output directory.
// node --expose-gc scripts/plugin-baseline/monitor/metrics.mjs "$RUN" 100
// Replay the actual guest bundle under a synthetic clock, with no real Vault,
// shell, network, user data or module hooks in the app.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { mock } from 'node:test';
import { join, resolve } from 'node:path';
import { setTimeout as setTimeoutReal } from 'node:timers';
import { setImmediate as turn } from 'node:timers/promises';
import { createFleet, epoch } from './fleet.mjs';
const dir = resolve(process.argv[2]);
const rounds = Number(process.argv[3] ?? 100);
// A strict probe for the original plugin's late secondary request. Unlike
// the QuickJS host, this fake deliberately allows pending work to finish.
const delayedDisk = process.argv[4] === '--delay-disk';
assert.ok(delayedDisk || process.argv[4] === undefined);
assert.ok(global.gc && Number.isInteger(rounds) && rounds >= 1 && rounds <= 1000);
assert.equal(readFileSync(join(dir, 'revision'), 'utf8').trim(), 'd2fa46fc8c50318e1898b60d85cb168e7276d01b');
const scratch = mkdtempSync(join(dir, 'metric-runtime.'));
const pkg = join(dir, 'monitor.ncpkg');
const fleet = createFleet();
const storage = new Map(),
  listeners = new Set(),
  subscriptions = [],
  timers = new Set(),
  refs = [];
let receive,
  instanceId,
  serial,
  sequence,
  requests = 0,
  pending = 0,
  processes = 0,
  updates = 0,
  maxBytes = 0,
  fail;
let hold, outage;
const lateKinds = [];
const viewId = 'com.binaricat.netcatty-monitor.workbench';
const nodes = new Map();
const register = (n) => {
  assert.ok(!nodes.has(n.id));
  nodes.set(n.id, n);
  n.children?.forEach(register);
};
const detach = (n) => {
  nodes.delete(n.id);
  n.children?.forEach(detach);
};
function postMessage(id, v) {
  try {
    assert.equal(id, viewId);
    assert.equal(v.instanceId, instanceId);
    assert.equal(v.sequence, ++sequence);
    assert.equal(v.kind, 'host-ui.v2.update');
    updates++;
    maxBytes = Math.max(maxBytes, Buffer.byteLength(JSON.stringify(v)));
    for (const o of v.ops) {
      const p = nodes.get(o.parentId ?? o.nodeId);
      assert.ok(p, o.op + ' missing node ' + (o.parentId ?? o.nodeId));
      if (o.op === 'insert') {
        register(o.node);
        p.children.splice(o.index, 0, o.node);
      } else if (o.op === 'remove') {
        detach(p.children.splice(o.index, 1)[0]);
      } else if (o.op === 'replaceProps') {
        p.props = o.props;
        p.events = o.events;
      } else if (o.op === 'setText') p.text = o.text;
      else assert.fail(o.op);
    }
  } catch (e) {
    fail ??= e;
  }
}
function track(name) {
  return async (args) => {
    if (!receive) lateKinds.push(args.command?.includes('nvidia-smi') ? 'gpu' : name);
    requests++;
    pending++;
    try {
      if (args.command?.includes('ps -axo pid=')) processes++;
      if (hold && hold.when(args)) await hold.promise;
      if (outage) {
        const attempts =
          name === 'probeHost'
            ? outage.rdp
            : args.command?.includes('OSFAM:linux') &&
                args.hostBindingToken === fleet.hosts[0].hostBindingToken
              ? outage.ssh
              : null;
        if (attempts) {
          attempts.push(outage.elapsed);
          if (attempts.length <= 3) throw new Error('temporarily offline');
        }
      }
      return await fleet.vault[name](args);
    } finally {
      pending--;
    }
  };
}
const ctx = {
  views: {
    postMessage,
    setBadge: async () => {},
    onDidReceiveMessage(id, cb) {
      assert.equal(id, viewId);
      assert.ok(!receive);
      receive = cb;
      return {
        dispose() {
          receive = null;
        },
      };
    },
  },
  storage: {
    get: async (key) => structuredClone(storage.get(key)),
    set: async (k, v) => storage.set(k, structuredClone(v)),
  },
  subscriptions: { add: (d) => subscriptions.push(d) },
  environment: {
    locale: 'en',
    theme: 'dark',
    onDidChange(cb) {
      listeners.add(cb);
      return {
        dispose() {
          listeners.delete(cb);
        },
      };
    },
  },
  vault: { ...fleet.vault, execHostCommand: track('execHostCommand'), probeHost: track('probeHost') },
  logger: {
    warn(...args) {
      fail ??= new Error(JSON.stringify(args));
    },
  },
};
function installClock() {
  mock.timers.enable({ apis: ['Date', 'setTimeout', 'setInterval'], now: epoch });
  for (const kind of ['Interval', 'Timeout']) {
    const start = globalThis['set' + kind],
      stop = globalThis['clear' + kind];
    globalThis['set' + kind] = (fn, ms, ...args) => {
      const id = start(() => {
        if (kind === 'Timeout') timers.delete(id);
        fn(...args);
      }, ms);
      timers.add(id);
      return id;
    };
    globalThis['clear' + kind] = (id) => {
      timers.delete(id);
      stop(id);
    };
  }
}
async function tick(ms = 0) {
  mock.timers.tick(ms);
  for (let i = 0; i < 6; i++) {
    await turn();
    mock.timers.tick(0);
    if (fail) throw fail;
  }
}
const all = () => [...nodes.values()];
const text = (n) => n.text ?? n.children?.map(text).join('') ?? '';
async function emit(type, props) {
  receive({ instanceId, kind: 'host-ui.event', event: { type, ...props, eventId: ++serial } });
  await tick();
}
async function click(label) {
  const buttons = all().filter((n) => n.events?.includes('click'));
  const target = buttons.find(
    (n) => n.props?.layout?.tooltip === label || text(n).trim() === label || n.props?.label === label,
  );
  assert.ok(
    target,
    label +
      ' missing ' +
      JSON.stringify(
        buttons
          .slice(0, 35)
          .map((n) => [n.kind, n.props?.layout?.tooltip, n.props?.label, text(n).slice(0, 24)]),
      ),
  );
  await emit('click', { nodeId: target.id });
}
async function measure() {
  const measurements = all()
    .filter((n) => n.events?.includes('measure'))
    .map((n) => ({
      nodeId: n.id,
      left: 0,
      top: 0,
      width: 360,
      height: Number.isFinite(n.props?.layout?.height) ? n.props.layout.height : 288,
    }));
  if (measurements.length) await emit('measure', { nodeId: measurements[0].nodeId, measurements });
}
const drawings = () => all().flatMap((n) => n.props?.layout?.drawing ?? []);
// Thresholds, grid lines and hover guides are also strokes in the new renderer.
const traces = () => drawings().filter((c) => c.kind === 'stroke' && !c.dash);
async function open(i) {
  instanceId = 'v1-' + i;
  serial = 0;
  sequence = 0;
  register({ id: '~', children: [] });
  receive({ kind: 'host-ui.open', instanceId });
  receive({ kind: 'host-ui.viewport', instanceId, width: 1100, height: 760 });
  await tick();
}
async function visibility(visible) {
  receive({ kind: 'host-ui.visibility', instanceId, visible });
  await tick();
}
async function close() {
  receive({ kind: 'host-ui.close', instanceId });
  instanceId = null;
  nodes.clear();
  assert.equal(listeners.size, 0);
  const before = [requests, updates];
  await tick(15000);
  assert.deepEqual([requests, updates], before);
  assert.equal(timers.size, 0);
  assert.equal(pending, 0);
}
async function recovery() {
  await open('recovery');
  const before = [...fleet.samples];
  outage = { elapsed: 0, ssh: [], rdp: [] };
  // After 3 failures the original engine waits 10, 20 and 30 seconds.
  // The other host must continue sampling every 5 seconds throughout.
  for (let i = 1; i <= 14; i++) {
    outage.elapsed += 5;
    await tick(5000);
    assert.equal(fleet.samples[1], before[1] + i);
    assert.equal(pending, 0);
  }
  assert.deepEqual(outage.ssh, [5, 15, 35, 65, 70]);
  assert.deepEqual(outage.rdp, outage.ssh);
  assert.deepEqual(fleet.samples, [before[0] + 2, before[1] + 14, before[2] + 2]);
  const { ssh, rdp } = outage;
  outage = undefined;
  await close();
  return { ssh, rdp };
}
async function until(label) {
  for (let i = 0; i < 25; i++) {
    if (text(nodes.get('~')).includes(label)) return;
    await new Promise((r) => setTimeoutReal(r, 10));
    await tick(100);
  }
  assert.fail(label + ' missing: ' + text(nodes.get('~')).slice(-280));
}
async function replay() {
  await click('+ Select Vault Hosts');
  assert.deepEqual(fleet.samples, [1, 1, 1]);
  await tick(4999);
  assert.deepEqual(fleet.samples, [1, 1, 1]);
  await tick(1);
  for (let i = 0; i < 4; i++) await tick(5000);
  assert.deepEqual(fleet.samples, [6, 6, 6]);
  await measure();
  assert.equal(traces().length, 5);
  assert.equal(drawings().filter((c) => c.kind === 'fill').length, 5);
  await click('Table');
  await click('Compare');
  await measure();
  assert.equal(traces().length, 11);
  const surfaces = all().filter((n) => n.events?.includes('pointermove') && n.events.includes('measure'));
  assert.equal(surfaces.length, 5);
  const nodeId = surfaces[0].id;
  const count = drawings().length;
  await emit('pointermove', { nodeId, x: 348, y: 58, buttons: 0 });
  assert.ok(drawings().length > count);
  assert.match(text(surfaces[0]), /40\.5%/);
  await emit('mouseleave', { nodeId });
  assert.equal(drawings().length, count);
  await click('Wallboard');
  await click('api-east');
  await until('Processes');
  await measure();
  assert.equal(traces().length, 7);
  await click('Processes');
  await until('sshd');
  const before = processes;
  assert.ok(before > 0);
  await tick(6000);
  assert.equal(processes, before + 1);
  await click('Services & Containers');
  await until('Services (1)');
  await measure();
  await until('sshd.service');
  await tick(6000);
  assert.equal(processes, before + 1);
  await click('← Back to Fleet');
  await click('Cards');
  async function interval(seconds) {
    const select = all().find((n) => n.kind === 'Select' && n.props.options[0]?.label === '1s');
    assert.ok(select);
    await emit('input', { nodeId: select.id, value: String(seconds) });
  }
  // V1's already-armed timeout completes at its old cadence. The next
  // collection uses the changed interval and no duplicate timer is added.
  await interval(1);
  await tick(5000);
  const one = [...fleet.samples];
  await tick(999);
  assert.deepEqual(fleet.samples, one);
  await tick(1);
  // RDP probes keep V1's five-second minimum even in the fastest mode.
  assert.deepEqual(fleet.samples, [one[0] + 1, one[1] + 1, one[2]]);
  await interval(5);
  await tick(1000);
  const five = [...fleet.samples];
  assert.deepEqual(five, [one[0] + 2, one[1] + 2, one[2]]);
  await tick(2999);
  assert.deepEqual(fleet.samples, five);
  await tick(1);
  assert.deepEqual(fleet.samples, [five[0], five[1], five[2] + 1]);
  await tick(1999);
  assert.deepEqual(fleet.samples, [five[0], five[1], five[2] + 1]);
  await tick(1);
  assert.deepEqual(
    fleet.samples,
    five.map((n) => n + 1),
  );
  await click('Pause');
  const paused = requests;
  await tick(15000);
  assert.equal(requests, paused);
  const old = [...fleet.samples];
  await click('Start');
  await click('Refresh');
  assert.deepEqual(
    fleet.samples,
    old.map((x) => x + 2),
  );
}
try {
  installClock();
  mkdirSync(join(scratch, 'chunks'));
  writeFileSync(join(scratch, 'package.json'), '{"type":"module"}');
  for (const path of execFileSync('unzip', ['-Z1', pkg], { encoding: 'utf8' }).split('\n')) {
    if (!/^(browser|chunks\/[\w-]+)\.js$/.test(path)) continue;
    writeFileSync(
      join(scratch, path),
      execFileSync('unzip', ['-p', pkg, path], { maxBuffer: 8 * 1024 * 1024 }),
    );
  }
  const { default: plugin } = await import(join(scratch, 'browser.js'));
  await plugin.activate(ctx);
  await open(0);
  await replay();
  await close();
  const retrySeconds = await recovery();
  const heap = [];
  let checkedPaths = 0;
  const visibilityStats = { hiddenSamples: [0, 0, 0], hiddenUpdates: 0, closeWhileHidden: 0 };
  async function cycle(i) {
    const before = [...fleet.samples];
    await open(i);
    const liveTimers = timers.size,
      liveListeners = listeners.size;
    await tick(5000);
    assert.deepEqual(
      fleet.samples,
      before.map((n) => n + 2),
    );
    const visible = [...fleet.samples];
    const frames = updates;
    await visibility(false);
    await visibility(false);
    await tick(5000);
    visibilityStats.hiddenUpdates += updates - frames;
    const hidden = [...fleet.samples];
    hidden.forEach((n, index) => {
      assert.ok(n === visible[index] || n === visible[index] + 1);
      visibilityStats.hiddenSamples[index] += n - visible[index];
    });
    await visibility(true);
    await visibility(true);
    const resumed = [...fleet.samples];
    await tick(5000);
    assert.deepEqual(
      fleet.samples,
      resumed.map((n) => n + 1),
    );
    assert.equal(timers.size, liveTimers);
    assert.equal(listeners.size, liveListeners);
    await measure();
    const plots = traces();
    assert.equal(plots.length, 5);
    refs.push(...plots.map((c) => new WeakRef(c.points)));
    if (i % 2 === 0) {
      await visibility(false);
      visibilityStats.closeWhileHidden++;
    }
    await close();
  }
  for (let i = 1; i <= rounds; i++) {
    await cycle(i);
    if (i % 10 === 0) {
      await turn();
      global.gc();
      // Avoid growing the measurement bookkeeping along with the test.
      checkedPaths += refs.length;
      assert.equal(refs.filter((r) => r.deref()).length, 0, 'plot data retained after closing a batch');
      refs.length = 0;
      heap.push(process.memoryUsage().heapUsed);
    }
  }
  // Dispose with the initial collection in flight. Delay the primary request
  // normally or the second-stage disk collection for the strict race probe.
  hold = {
    ...Promise.withResolvers(),
    when: (args) => args.command?.includes(delayedDisk ? 'DISKS:$disks' : 'OSFAM:linux'),
  };
  await open(rounds + 1);
  assert.equal(pending, 2);
  const before = [updates, requests];
  while (subscriptions.length) subscriptions.pop().dispose();
  assert.equal(receive, null);
  assert.equal(listeners.size, 0);
  nodes.clear();
  hold.resolve();
  await tick(0);
  await tick(15000);
  assert.equal(updates, before[0]);
  assert.equal(timers.size, 0);
  assert.equal(pending, 0);
  const lateRequests = requests - before[1];
  for (let i = 0; i < 4; i++) {
    await turn();
    global.gc();
  }
  const retained = refs.filter((r) => r.deref()).length;
  assert.equal(retained, 0);
  const report = {
    rounds,
    retrySeconds,
    visibilityStats,
    requests,
    pending,
    delayedDisk,
    lateRequests,
    lateKinds,
    updates,
    maxBytes,
    processes,
    heap,
    checkedPaths: checkedPaths + refs.length,
    retained,
    timers: timers.size,
    subscriptions: subscriptions.length,
  };
  writeFileSync(
    join(dir, delayedDisk ? 'metrics-delay-disk.json' : 'metrics.json'),
    JSON.stringify(report, null, 2),
  );
  console.log(report);
  assert.equal(lateRequests, 0, 'new requests submitted after disposal');
} finally {
  mock.timers.reset();
  rmSync(scratch, { recursive: true, force: true });
}
