import assert from 'node:assert/strict';
import { bindEnvironment, registerHostReactView } from './runtime.mjs';
import { basicKinds } from './boundary.mjs';

// Apply actual SDK mutations, so a missed removal or an out-of-order insert
// fails even when the next range itself is correct.
export function probe(Page, expected = 'ScrollArea', clipboard) {
  let receive, eventId = 0, peak = 0;
  const nodes = new Map();
  const root = { id: '~', children: [] };
  nodes.set(root.id, root);
  function attach(item) {
    assert.ok(basicKinds.has(item.kind));
    assert.ok(!nodes.has(item.id));
    nodes.set(item.id, item);
    item.children?.forEach(attach);
    peak = Math.max(peak, nodes.size - 1);
  }
  function detach(item) {
    assert.ok(nodes.delete(item.id));
    item.children?.forEach(detach);
  }
  const instanceId = 'library';
  const views = {
    onDidReceiveMessage(_, listener) {
      receive = listener;
      return { dispose() { receive = null; } };
    },
    postMessage(_, update) {
      assert.ok(update.ops.length <= 4096);
      assert.ok(Buffer.byteLength(JSON.stringify(update)) <= 1048576);
      for (const op of update.ops) {
        if (op.op === 'insert') {
          const item = structuredClone(op.node);
          attach(item);
          nodes.get(op.parentId).children.splice(op.index, 0, item);
        } else if (op.op === 'remove') {
          detach(nodes.get(op.parentId).children.splice(op.index, 1)[0]);
        } else if (op.op === 'replaceProps') {
          Object.assign(nodes.get(op.nodeId), { props: op.props, events: op.events });
        } else {
          assert.equal(op.op, 'setText');
          nodes.get(op.nodeId).text = op.text;
        }
      }
    },
  };
  bindEnvironment(views, undefined, clipboard);
  const view = registerHostReactView(views, 'example', Page);
  receive({ kind: 'host-ui.open', instanceId });
  const area = root.children[0];
  assert.equal(area.kind, expected);
  const send = (type, data = {}) => receive({ kind: 'host-ui.event', instanceId,
    event: { eventId: ++eventId, type, nodeId: area.id, ...data } });
  return {
    area, send, nodes,
    peak: () => peak,
    scroll: (scrollLeft, scrollTop) => send('scroll', { scrollLeft, scrollTop }),
    measure: (width, height) => send('measure', {
      measurements: [{ nodeId: area.id, left: 0, top: 0, width, height }],
    }),
    cells: () => [...nodes.values()].filter(n => n.events?.includes('click')),
    close() {
      receive({ kind: 'host-ui.close', instanceId });
      view.dispose();
    },
  };
}

