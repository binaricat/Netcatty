// Replay each Electron PluginRemoteSurface input sequence through the real
// host event validator and the original V1 worker's SDK. The isolated view
// and worker message transport are local to the test. No live IPC or SSH.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

export function activeSearch({
  host, viewId, instanceId, nodes, flush, receive, record, advance, theme, locale, events,
}) {
  const { HostDrawnViewHost } = host('./electron/plugins/hostDrawnViewHost.cjs');
  const traces = JSON.parse(readFileSync(events, 'utf8'));
  const sender = {};
  let sequence = 0;
  const activation = {};
  const service = new HostDrawnViewHost({
    contributionService: {
      onDidPostViewMessage: () => ({ dispose() {} }),
      assertViewActivationCurrent: a => assert.equal(a, activation),
      runtimeSupervisor: {
        async notify(_, type, { viewId: target, message }) {
          assert.equal(type, 'plugin.view.message');
          assert.equal(target, viewId);
          assert.equal(message.instanceId, instanceId);
          receive(message.kind, { event: message.event });
        },
      },
    },
  });
  const field = () => nodes().find(n => n.element === 'input' && n.attributes?.type === 'search');
  const exists = input => nodes().some(n => n.id === input.id);
  const send = async (node, event) => {
    const data = { ...event, nodeId: node.id, eventId: ++sequence };
    await flush(() => service.event(instanceId, data, sender));
    await advance(0);
  };
  return async (name, reopen) => {
    const trace = traces.find(t => t.name === name && t.language === locale && t.theme === theme);
    assert(trace, name);
    service.instances.set(instanceId, { sender, activation, viewId });
    try {
      const placeholder = field().attributes.placeholder;
      const steps = {};
      const perform = async key => {
        const node = field();
        assert.equal(node.attributes.placeholder, placeholder);
        let exit;
        for (const event of trace[key].events) {
          await send(node, event);
          if (!exists(node)) {
            exit = event.type;
            break;
          }
        }
        if (reopen && ['cleared', 'empty'].includes(key)) {
          assert.equal(exit, 'keydown');
          assert.notEqual(field().attributes.placeholder, placeholder);
          steps[key] = { exit, destination: field().attributes.placeholder };
          await reopen();
          assert.equal(field().attributes.placeholder, placeholder);
        } else {
          assert.equal(exit, undefined);
          assert.equal(field().attributes.value ?? '', trace[key].value);
          steps[key] = { value: trace[key].value };
        }
      };
      for (const key of ['draft', 'clicked', 'typed', 'cleared', 'empty']) await perform(key);
      record('active-search', { name, steps });
    } finally {
      service.instances.delete(instanceId);
    }
  };
}
