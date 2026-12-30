// Test-only package entry. Stock sources, mock host responses and clock from
// the Electron replay. No network, commands, user profile or real host handles.
import plugin from './stock/index';
import { createFleet, epoch } from './fleet.mjs';

function clock(report) {
  let now = epoch,
    pumping = false,
    paused = false;
  const timers = new Map();
  const { setTimeout: later, clearTimeout: cancel, setInterval: repeat, clearInterval: stop } = globalThis;
  const original = Date.now;
  Date.now = () => now;
  const polls = () => [...timers.values()].filter((item) => item.delay === 5000 && !item.interval).length;
  function advance(ms) {
    // Node's mock.timers.tick advances Date before firing due callbacks,
    // including the two-second clock used as the chart's right edge.
    now += ms;
    while (true) {
      const next = [...timers.values()].sort((a, b) => a.due - b.due)[0];
      if (!next || next.due > now) break;
      if (next.interval) next.due += next.delay;
      else timers.delete(next);
      next.run();
    }
  }
  function pump() {
    if (pumping) return;
    pumping = true;
    queueMicrotask(() => {
      pumping = false;
      if (polls() === 3) {
        if (now === epoch) {
          advance(4999);
          if (polls() !== 3) throw new Error('A host refreshed too early');
          advance(1);
        } else if (now < epoch + 25000) advance(5000);
        else report(now, polls());
      } else if (!paused && !polls() && now === epoch + 25000) {
        // Only a pause clears all three scheduled jobs together.
        paused = true;
        advance(15000);
        report(now, polls());
      }
    });
  }
  const schedule =
    (interval) =>
    (fn, delay, ...args) => {
      if (!(delay >= 1000)) return (interval ? repeat : later)(fn, delay, ...args);
      const job = { run: () => fn(...args), delay, interval, due: now + delay };
      timers.set(job, job);
      if (delay === 5000) pump();
      return job;
    };
  globalThis.setTimeout = schedule(false);
  globalThis.setInterval = schedule(true);
  globalThis.clearTimeout = (id) => {
    if (timers.delete(id)) pump();
    else cancel(id);
  };
  globalThis.clearInterval = (id) => {
    if (!timers.delete(id)) stop(id);
  };
  return () => {
    timers.clear();
    Date.now = original;
    Object.assign(globalThis, {
      setTimeout: later,
      clearTimeout: cancel,
      setInterval: repeat,
      clearInterval: stop,
    });
  };
}

export default {
  activate(ctx) {
    globalThis.structuredClone ??= (value) => (value == null ? value : JSON.parse(JSON.stringify(value)));
    const fleet = createFleet();
    const storage = new Map();
    const dispose = clock((now, scheduled) => {
      // A tab label can render before its contents, and the command column
      // is virtualized on narrow screens. Require all actual reads by pause.
      const required = ['stats', 'rdp', 'disks', 'gpu', 'processes', 'services', 'ports', 'audit'];
      const missing = now < epoch + 40000 ? [] : required.filter((key) => !fleet.requests.has(key));
      const status = fleet.requests.has('unknown')
        ? 'unrecognized host command'
        : missing.length
          ? 'missing probes ' + missing.join(',')
          : [now - epoch, scheduled, ...fleet.samples].join('/');
      return ctx.storage.set('sample-state', status);
    });
    ctx.subscriptions.add({ dispose });
    return plugin.activate({
      views: ctx.views,
      environment: ctx.environment,
      logger: ctx.logger,
      subscriptions: ctx.subscriptions,
      vault: fleet.vault,
      storage: {
        get: async (key) => structuredClone(storage.get(key)),
        set: async (key, value) => storage.set(key, structuredClone(value)),
      },
    });
  },
};
