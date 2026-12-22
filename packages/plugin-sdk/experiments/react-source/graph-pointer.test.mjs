import assert from 'node:assert/strict';
import { test } from 'node:test';
import { useState } from './author-react.mjs';
import { jsx, registerHostReactView } from './runtime.mjs';
import { compileRules } from './style.mjs';
import { currentView } from './view-events.mjs';

function dial(t, css, options = {}) {
  let receive, root, sequence = 0, owner;
  const seen = [];
  function record(event) {
    seen.push([event.type, event.target.id, owner.hasPointerCapture(event.pointerId), event.clientX]);
  }
  function global(event) {
    record(event);
    if (event.type !== 'pointermove') {
      for (const type of ['pointermove', 'pointerup', 'pointercancel']) currentView().remove(type, global);
    }
  }
  function Dial() {
    const [count, change] = useState(0);
    return jsx('section', {
      id: 'dial',
      onPointerDown(event) {
        owner = event.currentTarget;
        owner.setPointerCapture(event.pointerId);
        record(event);
        if (options.view)
          for (const type of ['pointermove', 'pointerup', 'pointercancel']) currentView().add(type, global);
        change(n => n + 1);
      },
      onPointerMove: options.view ? undefined : record,
      onPointerUp: options.view ? undefined : record,
      onPointerCancel: options.view ? undefined : record,
      children: jsx('div', {
        children: [
          jsx('span', {
            id: 'tick',
            onPointerMove: options.hover,
            children: String(count),
          }, 'mark'),
          jsx('span', { id: 'passive', children: 'N' }, 'label'),
        ],
      }),
    });
  }
  const view = registerHostReactView({
    onDidReceiveMessage(_, fn) {
      receive = fn;
      return { dispose() { receive = null; } };
    },
    postMessage(_, { ops }) {
      for (const op of ops) if (op.op === 'insert') root ??= op.node;
    },
  }, 'dial', Dial, compileRules(css, 'compass.css'));
  t.after(() => view.dispose());
  const instanceId = 'plot';
  receive({ kind: 'host-ui.open', instanceId });
  const [tick, passive] = root.children[0].children;
  return {
    tick, passive, seen,
    owner: () => owner,
    close: () => receive({ kind: 'host-ui.close', instanceId }),
    fire(type, x = 13, buttons = /down|move/.test(type) ? 1 : 0) {
      assert(tick.events.includes(type));
      receive({ kind: 'host-ui.event', instanceId,
        event: { nodeId: tick.id, eventId: ++sequence, type, x, pointerId: 1,
          button: type === 'pointerdown' ? 0 : -1, buttons } });
    },
  };
}

for (const [name, css] of [
  ['active styling', '#tick:active {opacity:0.5}'],
  ['pointer pass-through', 'section {pointer-events:none} #tick {pointer-events:auto}'],
]) {
  test('an ancestor can claim an indirect press through ' + name + ' without a stale capture', (t) => {
    const chart = dial(t, css);
    assert.deepEqual(chart.passive.events, []);
    for (let i = 0; i < 100; i++) {
      chart.fire('pointerdown');
      chart.fire('pointermove', -92);
      const end = i % 2 ? 'pointerup' : 'pointercancel';
      chart.fire(end, -121);
      assert.deepEqual(chart.seen.splice(0), [
        ['pointerdown', 'tick', true, 13],
        ['pointermove', 'dial', true, -92],
        [end, 'dial', true, -121],
      ]);
      assert.equal(chart.owner().hasPointerCapture(1), false);
    }
    chart.fire('pointerdown');
    chart.close();
    assert.equal(chart.owner().hasPointerCapture(1), false);
  });
}

test('a delegated, drag-only plot can finish through the view without a permanent hover stream', (t) => {
  const chart = dial(t, 'section {touch-action:none} #tick:active {opacity:.5}', { view: true });
  assert.equal(chart.tick.props.layout.dragOnly, true);
  assert.deepEqual(chart.passive.events, []);
  chart.fire('pointerdown');
  chart.fire('pointermove', 144);
  chart.fire('pointercancel', 156);
  assert.deepEqual(chart.seen, [
    ['pointerdown', 'tick', true, 13],
    ['pointermove', 'dial', true, 144],
    ['pointercancel', 'dial', true, 156],
  ]);
  assert.equal(chart.owner().hasPointerCapture(1), false);
});

test('an authored hover handler still receives idle movement beside a delegated drag', (t) => {
  const hover = [];
  const chart = dial(t, 'section {touch-action:none} #tick:active {opacity:.5}', {
    view: true, hover: e => hover.push(e.clientX),
  });
  assert.equal(chart.tick.props.layout?.dragOnly, undefined);
  chart.fire('pointermove', 21, 0);
  chart.fire('pointerdown');
  chart.fire('pointermove', 100);
  chart.fire('pointerup');
  chart.fire('pointermove', 33, 0);
  assert.deepEqual(hover, [21, 33]);
});
