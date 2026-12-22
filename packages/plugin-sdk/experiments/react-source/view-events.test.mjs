import assert from 'node:assert/strict';
import test from 'node:test';
import { setTimeout as sleep } from 'node:timers/promises';
import { currentView, viewEvents } from './view-events.mjs';
import * as bindings from './window-bindings.mjs';

test('separate views receive only their own drag events and restore nested scopes after errors', () => {
  const a = viewEvents(),
    b = viewEvents();
  const seen = [];
  function onMove(e) {
    seen.push(e.clientX);
    assert.equal(currentView(), a);
    assert.throws(
      () =>
        b.run(() => {
          throw new Error('nested');
        }),
      /nested/,
    );
    assert.equal(currentView(), a);
    bindings['window.removeEventListener']('pointermove', onMove);
  }
  a.run(() => bindings['window.addEventListener']('pointermove', onMove));
  b.add('pointermove', () => seen.push('b'));
  a.emit({ type: 'pointermove', clientX: 23 });
  a.emit({ type: 'pointermove', clientX: 22 });
  b.emit({ type: 'pointermove', clientX: 21 });
  b.close();
  b.emit({ type: 'pointermove', clientX: 20 });
  assert.deepEqual(seen, [23, 'b']);
  assert.throws(() => currentView(), /mounted/);
  assert.throws(() => a.add('keydown', () => {}), /Unsupported/);
  a.close();
});

test('disposing a view cancels repeated and queued callbacks without cancelling another view', async () => {
  let count = 0;
  for (let i = 0; i < 100; i++) {
    const a = viewEvents();
    a.run(() => {
      bindings['window.setTimeout'](() => ++count, 0);
      bindings['window.setInterval'](() => ++count, 1);
    });
    a.close();
    a.close();
  }
  const b = viewEvents();
  await new Promise((resolve) =>
    b.schedule(
      false,
      () => {
        assert.equal(currentView(), b);
        resolve();
      },
      1,
    ),
  );
  b.close();
  await sleep(10);
  assert.equal(count, 0);
});

test('clipboard writes require the current view and approval and never outlive the page', async () => {
  const copy = bindings['navigator.clipboard.writeText'];
  const calls = [];
  const view = viewEvents({
    writeText: async (text, title) => {
      calls.push([text, title]);
      return text === '允许';
    },
  });
  await assert.rejects(copy('outside'), /mounted/);
  await assert.rejects(viewEvents().run(copy, 'missing'), /unavailable/);
  await view.run(copy, '允许');
  await assert.rejects(view.run(copy, 'deny'), /denied/);
  await assert.rejects(view.run(copy, 'x'.repeat(65537)), /limit/);
  await assert.rejects(view.run(copy, {}), /text/);
  view.close();
  await assert.rejects(view.run(copy, 'closed'), /unavailable/);
  assert.deepEqual(calls, [
    ['允许', 'Copy to Clipboard'],
    ['deny', 'Copy to Clipboard'],
  ]);
  assert.equal(bindings['navigator.clipboard.readText'], undefined);
});

test('a real JSX event resolves its own view and a closed instance cannot request a second copy', async (t) => {
  const { probe } = await import('./virtual-probe.mjs');
  const { jsx } = await import('./runtime.mjs');
  const calls = [];
  const writes = [];
  const copy = bindings['navigator.clipboard.writeText'];
  function Page() {
    return jsx('button', { children: 'Copy', onClick: () => writes.push(copy('示例')) });
  }
  const make = (id) =>
    probe(Page, 'Button', {
      writeText(text) {
        calls.push([id, text]);
        return id === 2;
      },
    });
  const a = make(1);
  const b = make(2);
  t.after(() => b.close());
  a.send('click');
  await assert.rejects(writes[0], /denied/);
  a.close();
  b.send('click');
  await writes[1];
  assert.deepEqual(calls, [
    [1, '示例'],
    [2, '示例'],
  ]);
  await assert.rejects(copy('detached'), /mounted/);
});
