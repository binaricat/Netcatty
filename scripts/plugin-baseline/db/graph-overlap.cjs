// Repeat the first keyboard nudges on a fresh fixture. No system focus changes.
const assert = require('node:assert/strict');

module.exports = async function overlap(wc, theme, locale, render, click) {
  const init = await wc.executeJavaScript(`window.renderGraph('${theme}', '${locale}', false, false, true)`);
  click(282, 103);
  await render();
  for (const [keyCode, shift] of [['Enter', true], ['Right'], ['Right', true], ['Right', true], ['Down', true], ['Down', true]]) {
    for (const type of ['keyDown', 'keyUp'])
      wc.sendInputEvent({ type, keyCode, modifiers: shift ? ['shift'] : [] });
    await render();
  }
  click(409, 211);
  await render();
  const plus = init.controls.find(c => c.text === '+').rect;
  click(Math.round(plus.x + plus.width / 2), 340);
  const zoom = await render();
  assert.equal(await wc.executeJavaScript('document.querySelector(".ndb-graph-zoom-readout").innerText'), '104%');
  const centre = ({ rect: r }) => [r.x + r.width / 2, r.y + r.height / 2];
  let trace = 'sA eA sA sA sA sA sA sA';
  assert.equal(zoom.trace, trace);
  for (const [x, y, expected] of [[426, 215, 'A'], [438, 225, 'B'], [426, 215, 'B']]) {
    const hit = await wc.executeJavaScript(`document.elementFromPoint(${x},${y})?.closest('.ndb-graph-node')?.innerText`);
    for (const node of zoom.nodes.slice(0, 2)) {
      const { rect } = node;
      const [cx, cy] = centre(node);
      assert(rect.left < x && x < rect.right && rect.top < y && y < rect.bottom);
      assert.equal(Math.hypot(x - cx, y - cy) < rect.width / 2, x !== 438 || node.text === 'B');
    }
    assert.equal(hit, expected);
    click(x, y);
    const state = await render();
    trace += ' s' + expected;
    assert.equal(state.trace, trace);
    assert.equal(state.selection, expected);
    assert.equal(state.focus, expected);
    if (x === 438) {
      for (const type of ['keyDown', 'keyUp'])
        wc.sendInputEvent({ type, keyCode: 'Enter', modifiers: ['shift'] });
      trace += ' eB';
      assert.equal((await render()).trace, trace);
    }
  }
  wc.sendInputEvent({ type: 'mouseDown', x: 426, y: 215, button: 'left', clickCount: 1 });
  wc.sendInputEvent({ type: 'mouseMove', x: 526, y: 135, modifiers: ['leftButtonDown'] });
  const drag = await render();
  const [x, y] = centre(drag.nodes[1]);
  assert(Math.hypot(x - 529, y - 140) < 3, 'zoomed drag centre ' + [x,y]);
  assert.equal(drag.selection, 'B');
  wc.sendInputEvent({ type: 'mouseUp', x: 526, y: 135, button: 'left', clickCount: 1 });
  const released = await render();
  assert.equal(released.trace, trace);
  click(...centre(released.nodes[1]).map(Math.round));
  trace += ' sB';
  assert.equal((await render()).trace, trace);
  console.log('graph-overlap', theme, locale, trace);
};
