import React, { act } from 'react';
import { createRoot } from 'react-dom/client';
import 'v1-source/style.css';
import { GraphResultCanvas } from 'v1-source/ui/components/GraphResultCanvas';
import { createGraphCanvasState, fitGraphToViewport } from 'v1-source/ui/graphCanvasModel';

const nodes = ['A', 'B', 'C'].map(id => ({ id, labels: ['Person'], properties: { name: id } }));
const relationships = ['B', 'C'].map(id => ({
  id: 'A' + id, type: 'LINK', startNodeId: 'A', endNodeId: id, properties: {},
}));
const fixture = document.querySelector('#fixture');
const one = selector => fixture.querySelector(selector);
const stage = () => one('[role=application]');
const node = () => one('.ndb-graph-node');
function check(ok, label) { if (!ok) throw new Error(label); }
function near(actual, expected, label) {
  check(Math.abs(actual - expected) < 0.02, label + ': got ' + actual + ' expected ' + expected);
}
function world() {
  const matrix = new DOMMatrixReadOnly(one('.ndb-graph-world').style.transform);
  return { x: matrix.e, y: matrix.f, zoom: matrix.a };
}
function expectFit(width, height) {
  const state = createGraphCanvasState(nodes, relationships);
  const fitted = fitGraphToViewport(state, width, height, 68);
  for (const prop of ['x', 'y', 'zoom']) near(world()[prop], fitted.viewport[prop], 'fit ' + prop);
}

// Count active component-owned resources. React delegates events on its own
// root, so ignore listeners on that root, document, and descendants of stage.
function observe() {
  const tracked = new Map();
  const dragEvents = ['pointermove', 'pointerup', 'pointercancel', 'blur'];
  const prototype = EventTarget.prototype;
  for (const method of ['addEventListener', 'removeEventListener']) {
    const native = prototype[method];
    prototype[method] = function(type, callback, options) {
      const wheel = type === 'wheel' && this.matches?.('[role=application]');
      if (wheel || (this === window && dragEvents.includes(type))) {
        if (method === 'addEventListener') {
          if (wheel) check(options?.passive === false, 'wheel must be cancellable');
          tracked.set(callback, { target: this, type });
        } else if (tracked.get(callback)?.target === this && tracked.get(callback)?.type === type) {
          tracked.delete(callback);
        }
      }
      return native.call(this, type, callback, options);
    };
  }
  // Chromium rejects capture for untrusted pointer events. Record the attempt
  // and exercise the original fallback by moving and releasing on window.
  const captures = [];
  const capture = Element.prototype.setPointerCapture;
  Element.prototype.setPointerCapture = function(id) {
    captures.push([this === node() ? 'node' : this === stage() ? 'stage' : '?', id]);
    return capture.call(this, id);
  };
  const frames = new Map();
  const schedule = window.setTimeout;
  const cancel = window.clearTimeout;
  let serial = -1;
  window.setTimeout = (callback, ms, ...args) => {
    if (ms !== 16) return schedule(callback, ms, ...args);
    frames.set(--serial, callback);
    return serial;
  };
  window.clearTimeout = id => { if (!frames.delete(id)) cancel(id); };
  return {
    captures, frames,
    expect(...events) {
      const active = [...tracked.values()].map(value => value.type).sort().join(',');
      check(active === events.sort().join(','), 'active listeners: ' + active);
    },
    dragEvents,
  };
}

window.checkGraph = async () => {
  window.IS_REACT_ACT_ENVIRONMENT = true;
  const observed = observe();
  const root = createRoot(fixture);
  const selected = [], expanded = [];
  const mount = async (width, height) => {
    fixture.style.width = width + 'px';
    fixture.style.height = height + 'px';
    await act(() => root.render(
      <GraphResultCanvas nodes={nodes} relationships={relationships}
        onSelectNode={id => selected.push(id)} onExpandNode={n => expanded.push(n.id)} />
    ));
    observed.expect('wheel');
  };
  const clear = async () => {
    await act(() => root.render(null));
    observed.expect();
    check(!observed.frames.size, 'timer survived removal');
  };
  const emit = async (target, event) => {
    await act(() => { target.dispatchEvent(event); });
    return event.defaultPrevented;
  };
  const point = (target, type, x = 0, y = 0, pointerId = 7) =>
    emit(target, new PointerEvent('pointer' + type, { bubbles: true, clientX: x, clientY: y, pointerId }));
  const click = label => emit(one(`[aria-label="${label}"]`), new MouseEvent('click', { bubbles: true }));
  const fit = () => click('Fit graph');
  const report = {};
  await mount(640, 368);
  expectFit(640, 368);
  const line = one('.ndb-graph-edge-line');
  check(line.offsetWidth > 0 && getComputedStyle(line).backgroundColor !== 'rgba(0, 0, 0, 0)', 'invisible edge');
  report.initial = world();
  const rect = stage().getBoundingClientRect();
  check(rect.left === 97 && rect.top === 53 && rect.width === 640 && rect.height === 368, 'real stage rect');
  fixture.style.width = '930px';
  fixture.style.height = '520px';
  await fit();
  expectFit(930, 520);
  report.resized = world();
  for (const [label, factor] of [['Zoom in', 1.2], ['Zoom out', 1 / 1.2]]) {
    const start = world();
    await click(label);
    const changed = world();
    near(changed.zoom / start.zoom, factor, label);
    for (const [key, center] of [['x', 465], ['y', 260]]) {
      near((center - start[key]) / start.zoom, (center - changed[key]) / changed.zoom, label + ' center ' + key);
    }
  }
  await fit();
  const wheel = new WheelEvent('wheel', {
    bubbles: true, cancelable: true, clientX: rect.left + 115, clientY: rect.top + 78, deltaY: -400,
  });
  check(await emit(node(), wheel), 'wheel leaked into page scroll');
  const after = world(), before = report.resized;
  near(after.zoom / before.zoom, 1.25, 'maximum wheel factor');
  for (const [key, anchor] of [['x', 115], ['y', 78]]) {
    near((anchor - before[key]) / before.zoom, (anchor - after[key]) / after.zoom, 'cursor anchor ' + key);
  }
  report.zoomed = after;
  await point(stage(), 'down', 230, 174);
  observed.expect('wheel', ...observed.dragEvents);
  await point(window, 'up', 275, 154, 8);
  observed.expect('wheel', ...observed.dragEvents);
  await point(window, 'up', 275, 154);
  near(world().x - after.x, 45, 'pan x');
  near(world().y - after.y, -20, 'pan y');
  observed.expect('wheel');
  await point(stage(), 'down');
  await emit(window, new Event('blur'));
  observed.expect('wheel');
  await point(node(), 'down');
  await point(window, 'cancel');
  observed.expect('wheel');
  check(!selected.length, 'cancel selected a node');

  for (const [key, shiftKey, dx] of [['ArrowRight', false, 24], ['ArrowRight', true, 60], ['Enter', true, 0]]) {
    const start = node().getBoundingClientRect();
    check(await emit(node(), new KeyboardEvent('keydown', { bubbles: true, cancelable: true, key, shiftKey })), key);
    near(node().getBoundingClientRect().x - start.x, dx * world().zoom, 'keyboard displacement');
  }
  check(expanded.join() === 'A' && selected.join() === 'A,A', 'keyboard callbacks');
  const start = node().getBoundingClientRect();
  const edge = one('.ndb-graph-edge-line').style.transform;
  await point(node(), 'down', 320, 220);
  check(observed.captures.every(([_, id]) => id === 7) &&
    observed.captures.map(([type]) => type).join() === 'stage,stage,node,node', 'capture target');
  check(stage().classList.contains('is-dragging-node'), 'node drag became pan');
  for (let i = 1; i <= 8; i++) await point(window, 'move', 320 + i * 5, 220 + i * 2);
  check(observed.frames.size === 1, 'pointer moves did not coalesce');
  const [[id, frame]] = observed.frames;
  observed.frames.delete(id);
  await act(frame);
  near(node().getBoundingClientRect().x - start.x, 40, 'node x under zoom');
  near(node().getBoundingClientRect().y - start.y, 16, 'node y under zoom');
  check(one('.ndb-graph-edge-line').style.transform !== edge, 'edge did not move');
  await point(window, 'up', 368, 236);
  near(node().getBoundingClientRect().x - start.x, 48, 'last pointer position');
  observed.expect('wheel');
  await emit(node(), new MouseEvent('click', { bubbles: true }));
  check(selected.length === 2, 'drag caused selection');
  await clear();
  await mount(640, 368);
  await point(node(), 'down', 300, 200);
  await point(node(), 'up', 300, 200);
  await emit(node(), new MouseEvent('click', { bubbles: true }));
  await emit(node(), new MouseEvent('dblclick', { bubbles: true }));
  check(selected.join() === 'A,A,A' && expanded.join() === 'A,A', 'selection or expansion');
  const beforeReset = node().style.transform;
  await click('Reset layout');
  check(beforeReset !== node().style.transform, 'reset ignored');
  await clear();
  report.drag = 'pan, cancel, blur, coalescing, zoom, edges, release, keyboard';

  // The original deliberately rejects static and tiny/unknown layout boxes.
  // A later layout by itself does not re-run its initial fit effect.
  for (const mode of ['static', 'tiny']) {
    const rule = document.createElement('style');
    if (mode === 'static') rule.textContent = '[role=application]{position:static!important}';
    document.head.appendChild(rule);
    await mount(mode === 'static' ? 640 : 80, 368);
    const fallback = world();
    rule.remove();
    fixture.style.width = '640px';
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    check(JSON.stringify(world()) === JSON.stringify(fallback), 'unexpected resize fit ' + mode);
    await fit();
    expectFit(640, 368);
    check(JSON.stringify(fallback) !== JSON.stringify(world()), 'fallback ignored ' + mode);
    report[mode] = fallback;
    await clear();
  }
  for (let i = 0; i < 50; i++) {
    await mount(640, 368);
    await point(node(), 'down', 300, 200);
    await point(window, 'move', 334, 217);
    observed.expect('wheel', ...observed.dragEvents);
    check(observed.frames.size === 1, 'missing pending graph update');
    await clear();
  }
  await act(() => root.unmount());
  report.cleanup = '50 mid-drag removals, zero wheel/drag listeners or graph timers left';
  return report;
};
