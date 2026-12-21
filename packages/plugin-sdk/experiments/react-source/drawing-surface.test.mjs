import { createElement as h } from 'react';
import test from 'node:test';
import assert from 'node:assert/strict';
import { registerHostReactView } from '../../dist/hostReconciler.js';
import { DrawingSurface } from './drawing-surface.mjs';
import { drawing } from './drawing.mjs';

test('measured layers listen locally, ignore stale frames and retain captured moves outside', () => {
  let send,
    frame,
    painted = 0;
  const events = [];
  const listen = (e) => events.push([e.type, e.x, e.y, e.buttons, e.deltaY]);
  const draw = ({ width, height }) => {
    painted++;
    return { commands: drawing().stroke([0, 0, width, height], 0xffffffff).build() };
  };
  const view = registerHostReactView(
    {
      postMessage(_id, msg) {
        frame = msg;
      },
      onDidReceiveMessage(_id, cb) {
        send = cb;
        return {
          dispose() {
            send = null;
          },
        };
      },
    },
    'probe',
    () =>
      h(DrawingSurface, {
        height: 80,
        draw,
        onPointerMove: listen,
        onPointerDown: listen,
        onPointerUp: listen,
        onPointerCancel: listen,
        onDoubleClick: listen,
        onContextMenu: listen,
        onWheel: listen,
        onMouseLeave: listen,
      }),
  );
  for (let i = 0; i < 3; i++) {
    const instanceId = 'view' + i;
    send({ kind: 'host-ui.open', instanceId });
    const surface = frame.ops[0].node;
    const nodeId = surface.id;
    const emit = (eventId, type, props) =>
      send({ kind: 'host-ui.event', instanceId, event: { type, nodeId, eventId, ...props } });
    const measure = (id, left, width) =>
      emit(id, 'measure', { measurements: [{ nodeId, left, top: 18, width, height: 80 }] });
    const before = painted;
    measure(1, 15, 240);
    assert.equal(painted, before + 1);
    const bound = frame.ops.find((op) => op.nodeId === nodeId).events;
    assert.deepEqual(bound.sort(), [
      'contextmenu',
      'dblclick',
      'measure',
      'mouseleave',
      'pointercancel',
      'pointerdown',
      'pointermove',
      'pointerup',
      'wheel',
    ]);
    measure(2, 42, 240);
    assert.equal(painted, before + 1);
    emit(3, 'pointerdown', { x: 54, y: 22, buttons: 1 });
    emit(4, 'pointermove', { x: 2, y: 22, buttons: 1 });
    emit(4, 'pointermove', { x: 22, y: 22, buttons: 1 });
    emit(5, 'pointercancel', { x: 1, y: 70, buttons: 0 });
    emit(6, 'wheel', { x: 87, y: 26, deltaY: -12 });
    emit(7, 'mouseleave');
    assert.deepEqual(events.splice(0), [
      ['pointerdown', 12, 4, 1, undefined],
      ['pointermove', -40, 4, 1, undefined],
      ['pointercancel', -41, 52, 0, undefined],
      ['wheel', 45, 8, undefined, -12],
      ['mouseleave', undefined, undefined, undefined, undefined],
    ]);
    measure(8, 42, 0);
    assert.ok(frame.ops.some((o) => o.op === 'remove'));
    emit(9, 'pointerdown', { x: 1, y: 1 });
    assert.equal(events.length, 0);
    measure(10, 23, 300);
    assert.equal(painted, before + 2);
    send({ kind: 'host-ui.close', instanceId });
    emit(11, 'wheel', { x: 87, y: 26, deltaY: -12 });
    assert.equal(events.length, 0);
  }
  view.dispose();
  assert.equal(send, null);
});
