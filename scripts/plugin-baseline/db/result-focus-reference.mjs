#!/usr/bin/env node
// node scripts/plugin-baseline/db/result-focus-reference.mjs [V1 database source]
// Run the original offline SQLite regression. A hidden Electron window receives
// trusted Tab key events, without sending any input to the user's actual desktop.
import assert from 'node:assert/strict';
import { change, workbenchReference } from './workbench-reference.mjs';

// Runs inside the original closed shadow root's disposable test harness.
async function installProbe(content, surface) {
  const pane = content.querySelector('.ndb-results-pane');
  const toolbar = pane.querySelector('.ndb-subtab-bar');
  const search = toolbar.querySelector('.ndb-compact-search');
  const field = search.querySelector('input');
  const pin = search.previousElementSibling, action = search.nextElementSibling;
  const result = toolbar.querySelector('.ndb-subtab.is-active');
  if (!['Export', '导出'].includes(action.textContent.trim())) throw Error('Missing Export');
  const grid = () => surface.querySelectorAll('[data-plugin-widget-host="data-grid"] [role=gridcell]');
  for (let attempt = 0; grid().length !== 6; attempt++) {
    if (attempt === 100) throw Error('Missing sample grid');
    await new Promise(done => setTimeout(done, 40));
  }
  const elements = { pane, toolbar, pin, field, export: action, result };
  const keys = [];
  content.addEventListener('keydown', e => keys.push([e.key, e.isTrusted, e.shiftKey]), true);
  window.startFocus = () => pin.focus();
  window.readFocus = () => {
    const bounds = el => {
      const { left, right, top, bottom } = el.getBoundingClientRect();
      const { scrollLeft, clientWidth, scrollWidth } = el;
      return { left, right, top, bottom, scrollLeft, clientWidth, scrollWidth,
        overflow: getComputedStyle(el).overflowX };
    };
    const scrolled = [];
    for (let el = action; el; el = el.parentElement || el.getRootNode().host) {
      if (el.scrollLeft) scrolled.push(el.className);
    }
    const rect = bounds(action);
    const hit = content.elementFromPoint((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2);
    return {
      active: Object.keys(elements).find(name => elements[name] === content.activeElement) ?? null,
      keys: keys.splice(0), scrolled, hitExport: action.contains(hit),
      ...Object.fromEntries(Object.entries(elements).map(([name, el]) => [name, bounds(el)])),
      firstCell: bounds(grid()[0]),
    };
  };
}

// Runs inside the Electron test process. No synthetic focus on the clipped
// controls and no scrollIntoView: only the first, visible button is focused.
async function measureFocus(wc, theme, width) {
  const frames = {};
  async function record(stage, focus, backwards = false) {
    if (stage === 'pin') await wc.executeJavaScript('window.startFocus()');
    else if (stage !== 'initial') {
      const key = { key: 'Tab', code: 'Tab', windowsVirtualKeyCode: 9, nativeVirtualKeyCode: 48,
        modifiers: backwards ? 8 : 0 };
      for (const type of ['rawKeyDown', 'keyUp'])
        await wc.debugger.sendCommand('Input.dispatchKeyEvent', { type, ...key });
    }
    wc.invalidate();
    const data = await wc.executeJavaScript(
      'new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done(window.readFocus()))))',
    );
    if (focus) assert.equal(data.active, focus, stage);
    if (stage !== 'initial' && stage !== 'pin') assert.deepEqual(data.keys, [['Tab', true, backwards]]);
    const offset = data.pane.scrollLeft;
    assert.deepEqual(data.scrolled, offset ? ['ndb-results-pane'] : []);
    assert.equal(data.pane.overflow, 'hidden');
    assert.equal(data.toolbar.overflow, 'visible');
    if (frames.initial) {
      for (const key of ['toolbar', 'firstCell', 'field', 'export'])
        assert.ok(Math.abs(frames.initial[key].left - data[key].left - offset) < 0.6, key + ' drift');
    }
    if (stage === 'field' || stage === 'export') {
      const file = theme + '-' + width + '-04-sql-result-grid-' + stage + '.png';
      const png = (await wc.capturePage()).toPNG({ scaleFactor: 2 });
      writeFileSync(join(output, file), png);
      data.screenshot = { file, sha256: hash(png) };
    }
    frames[stage] = data;
  }
  await record('initial');
  await record('pin', 'pin');
  await record('field', 'field');
  await record('export', 'export');
  await record('reverse', 'field', true);
  await record('backToPin', 'pin', true);
  await record('messages', null, true);
  await record('chart', null, true);
  await record('result', 'result', true);
  assert.equal(frames.initial.pane.scrollLeft, 0);
  // Shorter translations can leave the button's centre visible even if
  // its right edge is still clipped. Check the actual visible rectangle.
  const initial = frames.initial;
  const center = (initial.export.left + initial.export.right) / 2;
  assert.equal(initial.hitExport, center >= initial.pane.left && center < initial.pane.right);
  if (width === 1100) assert.ok(initial.export.right <= initial.pane.right);
  if (width === 760 && language === 'en') assert.ok(initial.export.left > initial.pane.right);
  assert.equal(frames.export.hitExport, true);
  for (const stage of ['field', 'export']) {
    const data = frames[stage];
    const overflow = Math.max(0, initial[stage].right - initial.pane.right);
    // In the original Chinese layout the trailing six pixels of the button
    // are clipped, yet Chromium leaves the pane in place when focusing it.
    if (width === 760 && language === 'zh-CN') {
      assert.equal(data.pane.scrollLeft, 0);
      assert.ok(overflow < 8, stage + ' unexpected clipping');
    } else {
      assert.ok(Math.abs(data.pane.scrollLeft - overflow) < 0.6, stage + ' scroll');
    }
  }
  assert.equal(frames.reverse.pane.scrollLeft, frames.export.pane.scrollLeft);
  assert.equal(frames.result.pane.scrollLeft, 0);
  return frames;
}

await workbenchReference({
  name: 'result-focus',
  cases: ['01-welcome', '03-sqlite-connected', '03b-query-ready', '04-sql-result-grid'],
  clicks: 2,
  scope: 'V1 offline SQLite result toolbar keyboard focus',
  route(upstream) {
    const welcome = upstream.indexOf('  // 2. Open New Connection');
    const sample = upstream.indexOf('  // 3. Launch live Sample SQLite');
    const end = upstream.indexOf('  // 4. Switch to inline SQL Chart');
    assert.ok(welcome > 0 && sample > welcome && end > sample);
    return change(upstream.slice(0, welcome) + upstream.slice(sample, end), "await clickButton('Run');",
      "await snapshot('03b-query-ready'); await clickButton(context.environment.locale === 'en' ? 'Run' : '运行', true);");
  },
  adaptRenderer(surface, capture) {
    surface = change(surface, 'async ({ tree,', 'async ({ stage, tree,');
    surface = change(surface, '  const mono =',
      "  if (stage === '04-sql-result-grid.json') await (" + installProbe + ")(content, surface);\n  const mono =");
    capture = change(capture, 'const pairedLabels = {', `const pairedLabels = {
      '03-sqlite-connected.json': [['New Connection', '新建连接'], ['Ready', '就绪']],`);
    capture = change(capture, 'const data = { tree,', 'const data = { stage: file, tree,');
    capture = change(capture, '  const records = [];', `
      wc.debugger.attach('1.3');
      await wc.debugger.sendCommand('Emulation.setFocusEmulationEnabled', { enabled: true });
      const records = [];`);
    capture = change(capture, '        records.push({ name,',
      "        if (file === '04-sql-result-grid.json') state.keyboard = await (" + measureFocus +
      ")(wc, theme, width);\n        records.push({ name,");
    return { surface, capture };
  },
});
