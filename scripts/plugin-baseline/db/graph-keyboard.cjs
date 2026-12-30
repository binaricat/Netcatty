// Exercise original callbacks and transformed geometry through Chromium input.
// The host checks the same actions against the actual GPUI event stream.
const assert = require('node:assert/strict');

const steps = [
  ['shift-Enter', 'eA'], ['Right', 'sA', 'step'], ['shift-Right', 'sA', 'stride'],
  ['shift-Right', 'sA'], ['shift-Down', 'sA'], ['shift-Down', 'sA', 'overlap'],
  ['overlap', 'sA'], ['Tab'], ['shift-Enter', 'eB'], ['Down', 'sB', 'next'],
  ['shift-Tab'], ['shift-Enter', 'eA'], ['Left', 'sA'], ['Up', 'sA', 'back'],
];
const stages = [...steps.map(row => row[2]).filter(Boolean), 'pan', 'expand', 'resume'];

async function replay(wc, theme, locale, capture) {
  const render = () => wc.executeJavaScript(`(async () => {
    const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
    await frame(); await frame();
    await Promise.all(document.getAnimations().map(a => a.finished));
    await frame();
    const nodes = [...document.querySelectorAll('.ndb-graph-node')];
    return {
      trace: document.querySelector('.graph-proof-events')?.textContent,
      nodes: nodes.map(node => ({ text: node.innerText, rect: node.getBoundingClientRect().toJSON() })),
      selection: nodes.find(node => node.classList.contains('is-selected'))?.innerText,
      focus: nodes.find(node => node === document.activeElement)?.innerText,
      hit: document.elementFromPoint(409, 211)?.closest('.ndb-graph-node')?.innerText,
      shifted: document.elementFromPoint(284, 293)?.closest('.ndb-graph-node')?.innerText,
      world: document.querySelector('.ndb-graph-world').style.transform,
    };
  })()`);
  const click = (x, y) => {
    wc.sendInputEvent({ type: 'mouseMove', x, y });
    for (const type of ['mouseDown', 'mouseUp'])
      wc.sendInputEvent({ type, x, y, button: 'left', clickCount: 1 });
  };
  const init = await wc.executeJavaScript(`window.renderGraph('${theme}', '${locale}', false, false, true)`);
  click(282, 103);
  wc.sendInputEvent({ type: 'mouseMove', x: 4, y: 140 });
  const initial = await render();
  assert.equal(initial.selection, 'A');
  assert.equal(initial.focus, 'A', 'mouse focus');
  const expected = init.nodes.map(({ rect }) => ({ x: rect.x, y: rect.y }));
  const zoom = Number(init.world.match(/scale\(([.\d]+)\)/)[1]);
  let trace = 'sA';
  for (const [input, action, stage] of steps) {
    const shift = input.startsWith('shift-');
    const keyCode = input.replace('shift-', '');
    if (input === 'overlap') click(409, 211);
    else for (const type of ['keyDown', 'keyUp'])
      wc.sendInputEvent({ type, keyCode, modifiers: shift ? ['shift'] : [] });
    const state = await render();
    if (action) trace += ' ' + action;
    assert.equal(state.trace, trace, input + ' callbacks');
    if (action) assert.equal(state.focus, action[1], input + ' focus');
    if (action?.startsWith('s')) {
      assert.equal(state.selection, action[1]);
      const pos = expected[action[1] === 'A' ? 0 : 1];
      const by = (shift ? 60 : 24) * zoom;
      if (keyCode === 'Right') pos.x += by;
      if (keyCode === 'Left') pos.x -= by;
      if (keyCode === 'Down') pos.y += by;
      if (keyCode === 'Up') pos.y -= by;
    }
    for (const [i, { rect }] of state.nodes.entries())
      assert(Math.hypot(rect.x - expected[i].x, rect.y - expected[i].y) < 0.1, input + ' nudge');
    if (stage === 'overlap') {
      assert.equal(state.hit, 'A');
      for (const { rect } of state.nodes.slice(0, 2))
        assert(rect.x < 409 && rect.right > 409 && rect.y < 211 && rect.bottom > 211);
    }
    if (stage) await capture(stage, { ...state, zoom: init.zoom, world: init.world, locale, theme: init.theme });
  }
  // A pointer release may carry a newer coordinate than the last sample.
  // At 87% zoom this must still pan all three nodes by exactly (+55,+28).
  wc.sendInputEvent({ type: 'mouseMove', x: 230, y: 120 });
  wc.sendInputEvent({ type: 'mouseDown', x: 230, y: 120, button: 'left', clickCount: 1 });
  wc.sendInputEvent({ type: 'mouseMove', x: 260, y: 150, modifiers: ['leftButtonDown'] });
  wc.sendInputEvent({ type: 'mouseUp', x: 285, y: 148, button: 'left', clickCount: 1 });
  wc.sendInputEvent({ type: 'mouseMove', x: 4, y: 140 });
  const pan = await render();
  assert.equal(pan.trace, trace, 'dragging the stage must not clear selection');
  assert.equal(pan.selection, 'A');
  assert.equal(pan.shifted, 'C');
  for (const [i, { rect }] of pan.nodes.entries()) {
    assert(Math.hypot(rect.x - expected[i].x - 55, rect.y - expected[i].y - 28) < 0.1, 'pan');
  }
  await capture('pan', { ...pan, zoom: init.zoom, locale, theme: init.theme });
  for (const clickCount of [1, 2]) {
    wc.sendInputEvent({ type: 'mouseMove', x: 284, y: 293 });
    for (const type of ['mouseDown', 'mouseUp']) {
      wc.sendInputEvent({ type, x: 284, y: 293, button: 'left', clickCount });
    }
    trace += clickCount === 1 ? ' sC' : ' sC eC';
    const hit = await render();
    assert.equal(hit.selection, 'C');
    assert.equal(hit.focus, 'C');
    assert.equal(hit.trace, trace, 'click then double-click order');
  }
  wc.sendInputEvent({ type: 'mouseMove', x: 4, y: 140 });
  await capture('expand', { ...await render(), zoom: init.zoom, locale, theme: init.theme });
  // End a contact without a click, then pan with the left button. Releasing
  // a second button must not terminate the pan while left is still held.
  wc.debugger.attach('1.3');
  const dispatch = (type, x, y, button, buttons) => wc.debugger.sendCommand('Input.dispatchMouseEvent',
    { type, x, y, button, buttons, clickCount: type === 'mouseMoved' ? 0 : 1 });
  try {
    await wc.executeJavaScript(`{
      window.graphAbort = new AbortController();
      window.graphPointerLog = [];
      for (const type of ['pointerdown', 'pointerup', 'pointercancel'])
        document.addEventListener(type, e => window.graphPointerLog.push(e.pointerType + ':' + type),
          { signal: window.graphAbort.signal, capture: true });
    }`);
    await wc.debugger.sendCommand('Input.dispatchTouchEvent', {
      type: 'touchStart', touchPoints: [{ x: 330, y: 140, id: 0 }],
    });
    await wc.debugger.sendCommand('Input.dispatchTouchEvent', { type: 'touchCancel', touchPoints: [] });
    assert.equal((await render()).trace, trace, 'cancelled background press');
    await dispatch('mousePressed', 330, 140, 'left', 1);
    await dispatch('mouseMoved', 315, 154, 'none', 1);
    await dispatch('mousePressed', 315, 154, 'middle', 5);
    await dispatch('mouseReleased', 315, 154, 'middle', 1);
    await dispatch('mouseMoved', 294, 156, 'none', 1);
    await dispatch('mouseReleased', 294, 156, 'left', 0);
    await dispatch('mouseMoved', 4, 140, 'none', 0);
    const state = await render();
    const pointerLog = await wc.executeJavaScript('window.graphPointerLog');
    assert.deepEqual(pointerLog, ['touch:pointerdown', 'touch:pointercancel', 'mouse:pointerdown', 'mouse:pointerup']);
    assert.equal(state.selection, 'C');
    assert.equal(state.trace, trace);
    for (const [i, { rect }] of state.nodes.entries()) {
      const previous = pan.nodes[i].rect;
      assert(Math.hypot(rect.x - previous.x + 36, rect.y - previous.y - 16) < 0.1, 'pan after cancel');
    }
    await capture('resume', { ...state, pointerLog, zoom: init.zoom, locale, theme: init.theme });
  } finally {
    await wc.executeJavaScript('window.graphAbort?.abort(); delete window.graphAbort; delete window.graphPointerLog;');
    wc.debugger.detach();
  }
  if (process.env.NETCATTY_GRAPH_OVERLAP === '1') {
    await require('./graph-overlap.cjs')(wc, theme, locale, render, click);
  }
  if (process.env.NETCATTY_GRAPH_BLUR === '1') {
    await require('./graph-blur.cjs')(wc, theme, locale, render, click);
  }
}

// A and B touch while nudging. Counting connected red regions would merge
// them, so measure the selected fill against its independent reference ink.
function selectedDisc(frame, reference, pixels, limits, errors) {
  const selected = frame.nodes.find(n => n.text === frame.selection);
  const result = { keyAction: frame.trace, selection: frame.selection,
    ...disc(frame, selected, reference, pixels, limits, errors) };
  // Pan and double-click leave the unselected nodes far enough apart to
  // measure them, too. A transform applying only to A must not pass.
  if (/^graph-(pan|expand|resume)-/.test(frame.file)) {
    result.neighbors = {};
    for (const node of frame.nodes) if (node !== selected)
      result.neighbors[node.text] = disc(frame, node, reference, pixels, limits, errors);
  }
  return result;
}

function disc(frame, node, reference, pixels, limits, errors) {
  const x = 2 * node.rect.x + node.rect.width, y = 2 * node.rect.y + node.rect.height;
  const at = (i, j) => 4 * (Math.floor(j) * 1280 + Math.floor(i));
  const color = reference.subarray(at(x, y), at(x, y) + 3);
  const painted = (data, p) => color.every((c, n) => Math.abs(c - data[p + n]) <= 10);
  function measure(data) {
    let sx = 0, sy = 0, size = 0;
    for (let i = Math.floor(x) - 40; i <= x + 40; i++) {
      for (let j = Math.floor(y) - 40; j <= y + 40; j++) {
        if (!painted(data, at(i, j))) continue;
        sx += i + 0.5;
        sy += j + 0.5;
        size++;
      }
    }
    return size && { x: sx / size, y: sy / size, radius: Math.sqrt(size / Math.PI) };
  }
  const expected = measure(reference);
  const actual = measure(pixels);
  assert(expected && Math.hypot(expected.x - x, expected.y - y) < 2 &&
    Math.abs(expected.radius - node.rect.width) <= limits.radiusError, 'Bad selected disc reference');
  if (!actual || Math.hypot(actual.x - expected.x, actual.y - expected.y) > limits.centerError ||
      Math.abs(actual.radius - expected.radius) > limits.radiusError)
    errors.push(node.text + ' missing or displaced during keyboard/drag replay');
  if (frame.file.startsWith('graph-overlap-')) {
    assert.equal(frame.hit, 'A');
    assert.equal(frame.selection, 'A');
    const p = at(409 * 2, 211 * 2);
    assert(painted(reference, p));
    if (!painted(pixels, p)) errors.push('later sibling paints over selection');
  }
  return { expected, actual };
}
module.exports = { replay, stages, selectedDisc };
