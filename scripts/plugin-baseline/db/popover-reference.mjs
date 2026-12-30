#!/usr/bin/env node
// The V1 plugin owns the context menu content. Electron owns placement and
// dismissal. Verify both halves of the boundary against the same event trace.
import assert from 'node:assert/strict';
import { change, workbenchReference } from './workbench-reference.mjs';

const cases = [
  '01-welcome', '03-sqlite-connected', '04-customers-menu',
  '05-outside-closed', '06-customers-menu', '07-escape-closed',
];

async function visitCustomers() {
  const row = () => find(n => n.element === 'button' && n.attributes?.title === 'customers');
  const menu = () => find(n => n.attributes?.['data-plugin-popover'] === 'true' &&
    !n.attributes['data-plugin-anchor']);
  const isOpen = () => Object.hasOwn(menu().attributes, 'open');
  for (const [opened, closed] of [
    ['04-customers-menu', '05-outside-closed'],
    ['06-customers-menu', '07-escape-closed'],
  ]) {
    assert.ok(!isOpen());
    const name = nodes(row()).find(n => n.element === 'span' && text(n) === 'customers');
    await fireEvent(name, { type: 'contextmenu', x: 125, y: 243 });
    await settle(isOpen);
    assert.equal(menu().attributes['data-plugin-anchor-x'], '125');
    assert.equal(menu().attributes['data-plugin-anchor-y'], '243');
    assert.equal(menu().attributes['data-plugin-popover-width'], '220');
    assert.equal(nodes(menu()).filter(n => n.attributes?.role === 'menuitem').length, 12);
    await snapshot(opened);
    await fireEvent(menu(), { type: 'dismiss' });
    await settle(() => !isOpen() && text(menu()) === '');
    assert.ok(row());
    await snapshot(closed);
  }
  assert.equal(secrets.size, 0);
}

async function measureMenu(content, popupRoot, locale, stage, events) {
  const opened = stage.endsWith('customers-menu.json');
  const en = locale === 'en';
  const labels = en
    ? ['Open Data', 'Design Structure', 'View ER Diagram', 'Analyze in BI Dashboard', 'Copy Name',
      'Generate SELECT', 'View DDL', 'Export Table', 'Dump Schema SQL', 'Truncate Table', 'Drop Object', 'Refresh']
    : ['查看数据', '设计表结构', '查看 ER 关系图', '在 BI 看板中分析', '复制名称',
      '生成 SELECT 语句', '查看建表 DDL', '导出表数据', '导出结构 SQL', '清空表数据', '删除对象', '刷新'];
  const check = (ok, what) => { if (!ok) throw Error(stage + ': ' + what); };
  function bounds(node) {
    const { x, y, width, height } = node.getBoundingClientRect();
    check(x >= 0 && y >= 0 && width > 0 && height > 0 && x + width <= innerWidth && y + height <= innerHeight,
      'clipped ' + node.className + ' ' + JSON.stringify({ x, y, width, height }));
    return { x, y, width, height };
  }
  function styles(node) {
    const s = getComputedStyle(node);
    return Object.fromEntries(['fontSize', 'fontFamily', 'fontWeight', 'lineHeight', 'borderRadius',
      'padding', 'margin', 'backgroundColor', 'color', 'borderColor', 'boxShadow'].map(key => [key, s[key]]));
  }
  const panels = document.querySelectorAll('[data-plugin-view-popover]');
  check(panels.length === Number(opened), 'wrong popover count ' + panels.length);
  const info = { opened, panel: null, items: [] };
  if (stage === '01-welcome.json') return info;
  const button = content.querySelector('button[title="customers"]');
  const title = button?.querySelector('.ndb-truncate');
  check(title?.innerText === 'customers' && button.querySelector('.ndb-row-est')?.innerText === '3', 'table');
  info.row = bounds(button);
  info.title = bounds(title);
  info.titleId = title.dataset.netcattyRemoteNode;
  window.readCustomerHover = () => ({
    hover: button.matches(':hover'),
    background: getComputedStyle(button).backgroundColor,
  });
  if (opened) {
    const panel = panels[0];
    check(popupRoot && panel.contains(popupRoot.host), 'missing nested popup root');
    info.panel = bounds(panel);
    info.panelStyle = styles(panel);
    const p = info.panel;
    check(p.width === 220 && p.x === 125 && p.y === 245 && p.height <= 420,
      'cursor placement ' + JSON.stringify(p));
    check(panel.scrollHeight === panel.clientHeight && panel.scrollWidth === panel.clientWidth, 'clipped menu');
    const buttons = [...popupRoot.querySelectorAll('[role=menu] button[role=menuitem]')];
    check(buttons.length === labels.length, 'rows ' + buttons.length);
    let bottom = p.y;
    info.items = buttons.map((node, index) => {
      const label = node.innerText.trim();
      const rect = bounds(node);
      check(label === labels[index], 'unexpected item ' + label);
      check(rect.x >= p.x && rect.x + rect.width <= p.x + p.width &&
        rect.y >= bottom && rect.y + rect.height <= p.y + p.height, 'overlap ' + label);
      const hit = popupRoot.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2);
      check(node.contains(hit), 'covered ' + label);
      const danger = node.classList.contains('is-danger');
      check(danger === (index === 9 || index === 10), 'danger state ' + label);
      bottom = rect.y + rect.height;
      const range = document.createRange();
      range.selectNodeContents(node);
      return { label, ...rect, danger, disabled: node.disabled, style: styles(node), text: bounds(range) };
    });
    info.separators = [...popupRoot.querySelectorAll('.ndb-menu-sep')].map(bounds);
    check(info.separators.length === 4, 'divider count');
  } else {
    check(content.elementFromPoint(125, 243) === title, 'context click misses customers');
  }
  const outside = content.elementFromPoint(40, 490);
  check(outside && !outside.closest('button, input, select, textarea, a'), 'outside hit a control');
  info.outside = { x: 40, y: 490, target: outside.className };
  events.length = 0;
  window.readMenuEvents = () => ({
    events: events.filter(e => ['contextmenu', 'dismiss'].includes(e.type)),
    mounted: Boolean(document.querySelector('[data-plugin-view-popover]')),
  });
  return info;
}

// Run input on the dedicated hidden test window, after recording the current
// frame. The next fixture must have been produced by exactly this event.
async function drive(wc, file, expected, state, assert) {
  if (!expected || file === '01-welcome.json') return;
  const escape = file === '06-customers-menu.json';
  const outside = file === '04-customers-menu.json';
  const action = escape ? 'Escape' : outside ? 'outside' : 'contextmenu';
  if (escape) {
    for (const type of ['keyDown', 'keyUp']) wc.sendInputEvent({ type, keyCode: 'Escape' });
  } else {
    const point = outside ? { x: 40, y: 490, button: 'left' } : { x: 125, y: 243, button: 'right' };
    wc.sendInputEvent({ type: 'mouseMove', x: point.x, y: point.y });
    for (const type of ['mouseDown', 'mouseUp']) wc.sendInputEvent({ type, ...point, clickCount: 1 });
  }
  const outcome = await wc.executeJavaScript(`(async () => {
    for (let i = 0; i < 40; i++) {
      await new Promise(resolve => setTimeout(resolve, 10));
      const result = window.readMenuEvents();
      if (result.events.length && !result.mounted) break;
    }
    await new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)));
    return window.readMenuEvents();
  })()`);
  assert.deepEqual(outcome.events, [expected], action + ' emitted ' + JSON.stringify(outcome));
  assert.equal(outcome.mounted, false, action + ' did not remove the portal');
  state.popover.action = { action, ...outcome };
}

// The live editor can finish tokenizing between captures. Check the actual menu
// rows and the area of the explorer obscured by them, excluding the hover row.
function checkPixels(image, info, hash) {
  const stride = image.getSize().width;
  const pixels = image.toBitmap();
  const ink = [];
  for (const row of info.items) {
    const bg = (Math.floor(2 * row.y + row.height) * stride + Math.floor(2 * row.x + 4)) * 4;
    const rect = row.text;
    let count = 0;
    for (let y = Math.ceil(2 * rect.y); y < 2 * (rect.y + rect.height); y++) {
      for (let x = Math.ceil(2 * rect.x); x < 2 * (rect.x + rect.width); x++) {
        const pixel = (y * stride + x) * 4;
        // Red danger text can share its green channel with a dark background.
        if (Math.max(
          Math.abs(pixels[pixel] - pixels[bg]),
          Math.abs(pixels[pixel + 1] - pixels[bg + 1]),
          Math.abs(pixels[pixel + 2] - pixels[bg + 2]),
        ) > 40) count++;
      }
    }
    if (count < 75) throw Error('Missing menu label: ' + row.label);
    ink.push(count);
  }
  const top = info.row.y + info.row.height + 4;
  const x = 125;
  const width = info.row.x + info.row.width - x;
  const crop = { x: 2 * x, y: 2 * top, width: 2 * width, height: 2 * (650 - top) };
  return { ink, explorer: hash(image.crop(crop).toBitmap()) };
}

await workbenchReference({
  name: 'popover', cases, clicks: 1,
  scope: 'Offline SQLite customers context menu, outside click and Escape',
  route(upstream) {
    const welcome = upstream.indexOf('  // 2. Open New Connection');
    const sample = upstream.indexOf('  // 3. Launch live Sample SQLite');
    const end = upstream.indexOf('  // Enter a real analytical SQL query');
    assert.ok(welcome > 0 && sample > welcome && end > sample);
    return upstream.slice(0, welcome) + upstream.slice(sample, end) + '  await (' + visitCustomers.toString() + ')();';
  },
  adaptRenderer(surface, capture) {
    capture = change(capture, 'const pairedLabels = {', `const pairedLabels = {
      '03-sqlite-connected.json': [['New Connection', '新建连接'], ['Ready', '就绪']],`);
    capture = change(capture, 'const data = { tree,', 'const data = { stage: file, tree,');
    surface = change(surface, 'async ({ tree,', 'async ({ stage, tree,');
    surface = change(surface, '  let content;', '  let content, popupRoot; const events = [];');
    surface = change(surface, 'onEvent={() => {}}', 'onEvent={event => events.push(event)}');
    surface = change(surface, 'content ??= shadow;', `{
      if (this.closest('[data-plugin-view-popover]')) popupRoot = shadow;
      else content ??= shadow;
    }`);
    surface = change(surface, '    if (!editor || hasEditor()) break;', `
    const line = hasEditor()?.querySelector('.view-lines .view-line');
    const icons = [...content.querySelectorAll('img')].filter(image => image.getBoundingClientRect().width);
    const loaded = icons.length && icons.every(image => image.complete && image.naturalWidth > 0);
    if (loaded && (!editor || (line?.getBoundingClientRect().height &&
      line.textContent.replaceAll(String.fromCharCode(160), ' ').includes('-- Connected to Sample SQLite')))) break;
    if (attempt === 99) throw Error('Missing SQLite editor or icons: ' + stage);`);
    surface = change(surface, '    theme: preset.id,', `
    popover: await (${measureMenu.toString()})(content, popupRoot, locale, stage, events),
    theme: preset.id,`);
    capture = change(capture, '        const shot = await wc.capturePage();', `
        if (state.popover.row) {
          const point = file.startsWith('05-') ? { x: 40, y: 490 } : { x: 125, y: 243 };
          wc.sendInputEvent({ type: 'mouseMove', ...point });
          await wc.executeJavaScript('new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done(true))))');
          state.popover.pointer = { ...point, ...await wc.executeJavaScript('window.readCustomerHover()') };
        }
        wc.invalidate();
        await wc.executeJavaScript('new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done(true))))');
        const shot = await wc.capturePage();`);
    capture = change(capture, '        writeFileSync(join(output, name), png);', `
        const indexInTrace = meta.findIndex(entry => entry.snapshot === file.slice(0, -5));
        assert.ok(indexInTrace >= 0);
        if (state.popover.row) {
          const image = require('electron').nativeImage.createFromBuffer(png);
          state.popover.pixels = (${checkPixels.toString()})(image, state.popover, hash);
        }
        await (${drive.toString()})(wc, file, meta[indexInTrace + 1]?.event, state, assert);
        writeFileSync(join(output, name), png);
        if (file.endsWith('-closed.json') || file.startsWith('06-')) {
          const first = file.startsWith('06-') ? '04-customers-menu' : '03-sqlite-connected';
          const original = records.find(r => r.name === theme + '-' + width + '-' + first + '.png');
          if (file.endsWith('-closed.json')) assert.equal(hash(raw), original.fixture, 'SQLite state changed');
          assert.deepEqual(state.popover.items, original.popover.items);
          assert.deepEqual(state.popover.row, original.popover.row);
          assert.deepEqual(state.popover.pixels, original.popover.pixels);
          state.popover.sameFullImage = hash(png) === original.image;
        }`);
    return { surface, capture };
  },
});
