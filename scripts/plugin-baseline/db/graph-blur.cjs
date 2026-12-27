// Isolated offscreen Chromium reference for graph_keyboard/blur.rs.
// Toggle focus inside the test web view only; no desktop window is activated.
const assert = require('node:assert/strict');

module.exports = async function blurReplay(wc, theme, locale, render, click) {
  await wc.executeJavaScript(`window.renderGraph('${theme}', '${locale}', false, false, true)`);
  const win = require('electron').BrowserWindow.fromWebContents(wc);
  const toggle = enabled => {
    if (enabled) win.focusOnWebView();
    else win.blurWebView();
    return render();
  };
  const move = (x, y) => wc.sendInputEvent({ type: 'mouseMove', x, y, modifiers: ['leftButtonDown'] });
  const press = (x, y) => {
    wc.sendInputEvent({ type: 'mouseMove', x, y });
    wc.sendInputEvent({ type: 'mouseDown', x, y, button: 'left', clickCount: 1 });
  };
  const check = async (trace, selection) => {
    const state = await render();
    assert.equal(state.trace, trace, 'selection callbacks');
    assert.equal(state.selection, selection);
    return state;
  };
  const loseFocus = async (x, y, count) => {
    await toggle(false);
    assert.equal(await wc.executeJavaScript('document.hasFocus()'), false, 'expected window to lose focus');
    const events = await wc.executeJavaScript('window.observedBlur');
    assert.deepEqual(events, Array(count).fill(true), 'trusted blur event missing');
    await toggle(true);
    move(x, y);
    wc.sendInputEvent({ type: 'mouseUp', x, y, button: 'left', clickCount: 1 });
    wc.sendInputEvent({ type: 'mouseMove', x: 4, y: 140 });
    await render();
    assert.equal(await wc.executeJavaScript('document.querySelectorAll(".is-dragging-node, .is-panning").length'), 0);
  };
  const center = (state, name) => {
    const { rect } = state.nodes.find(node => node.text === name);
    return [Math.round(rect.x + rect.width / 2), Math.round(rect.y + rect.height / 2)];
  };
  try {
    await toggle(true);
    assert.equal(await wc.executeJavaScript('document.hasFocus()'), true);
    await wc.executeJavaScript(`{
      window.watchGraphFocus = new AbortController();
      window.observedBlur = [];
      window.addEventListener('blur', e => window.observedBlur.push(e.isTrusted),
        {signal: window.watchGraphFocus.signal});
    }`);
    click(282, 103);
    await render();
    click(411, 214);
    await check('sA sB', 'B');
    press(320, 170);
    move(355, 190);
    const panned = await check('sA sB', 'B');
    assert.deepEqual(center(panned, 'A'), [317, 123]);
    await loseFocus(520, 300, 1);
    assert.equal((await check('sA sB', 'B')).world, panned.world);
    press(264, 285);
    await check('sA sB', 'C');
    await loseFocus(264, 285, 2);
    await check('sA sB', 'C');
    click(264, 285);
    await check('sA sB sC', 'C');
    press(317, 123);
    move(374, 86);
    assert.deepEqual(center(await check('sA sB sC', 'A'), 'A'), [374, 86]);
    await loseFocus(572, 300, 3);
    const after = await check('sA sB sC', 'A');
    const [x, y] = center(after, 'A');
    assert(Math.hypot(x - 572, y - 300) > 100, 'stale move displaced A');
    click(...center(after, 'B'));
    click(...center(await check('sA sB sC sB', 'B'), 'A'));
    const last = await check('sA sB sC sB sA', 'A');
    console.log('graph-blur', theme, locale, 'three trusted focus losses', last.trace);
  } finally {
    await wc.executeJavaScript('window.watchGraphFocus?.abort(); delete window.watchGraphFocus; delete window.observedBlur;');
    win.focusOnWebView();
  }
};
