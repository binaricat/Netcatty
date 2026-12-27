// Run graph-package.mjs with NETCATTY_GRAPH_SELECTION=1 in an isolated window.
// Exercise actual mouse selection rather than querying the style alone.
const assert = require('node:assert/strict');

module.exports = async function replay(wc, state) {
  const drag = async (x, y, end) => {
    wc.sendInputEvent({ type: 'mouseMove', x, y });
    wc.sendInputEvent({ type: 'mouseDown', x, y, button: 'left', clickCount: 1 });
    wc.sendInputEvent({ type: 'mouseMove', x: end, y, modifiers: ['leftButtonDown'] });
    wc.sendInputEvent({ type: 'mouseUp', x: end, y, button: 'left', clickCount: 1 });
    return wc.executeJavaScript('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(getSelection().toString()))))');
  };
  const labels = await wc.executeJavaScript(`Array.from(document.querySelectorAll('.ndb-graph-edge-label'),
    el => getComputedStyle(el).userSelect)`);
  assert.deepEqual(labels, ['none', 'none']);
  const { rect } = state.labels[0];
  const x = Math.round(rect.x + rect.width / 2);
  const y = Math.round(rect.y + rect.height / 2);
  const selection = await drag(x, y, x + 35);
  assert.equal(selection, '');
  const dx = await wc.executeJavaScript("document.querySelector('.ndb-graph-node').getBoundingClientRect().x") - state.nodes[0].rect.x;
  assert(Math.abs(dx - 35) < 0.1, 'dragging a link label must pan the stage');
  // Positive control in the same document. Do not read/write the clipboard.
  const script = `const sample = document.createElement('code');
    sample.id = 'selection-sample';
    sample.style.cssText = 'position:fixed;z-index:9999;top:0;left:0;width:220px;line-height:30px;background:white';
    sample.textContent = 'alpha beta';
    document.body.append(sample);`;
  await wc.executeJavaScript('(() => {' + script + '})()');
  try {
    const code = await drag(1, 12, 185);
    assert.equal(code, 'alpha beta');
    return { labels, dx, selection, code };
  } finally {
    await wc.executeJavaScript("document.getElementById('selection-sample').remove();getSelection().removeAllRanges()");
  }
};
