#!/usr/bin/env node
// Offline original workbench replay and Electron measurements. The click
// returned from each rendered button must match the event sent to V1.
import { measureTools } from './tools-reference.mjs';
import { checkToolsInk } from './tools-ink.cjs';
import assert from 'node:assert/strict';
import { change, workbenchReference } from './workbench-reference.mjs';

async function visitHistory() {
  const en = context.environment.locale === 'en';
  const tools = () => find(n => n.attributes?.id === 'ndb-topbar-tools-btn');
  const menu = () => find(n => n.attributes?.['data-plugin-anchor'] === 'ndb-topbar-tools-btn');
  const menuState = open => tools().attributes['aria-expanded'] === String(open) &&
    Object.hasOwn(menu().attributes, 'open') === open;
  const drawer = () => find(n => n.attributes?.role === 'dialog' &&
    n.attributes['aria-label'] === (en ? 'Query History & Snippets' : '查询历史与代码片段'));
  assert.ok(menuState(false) && !drawer());
  await clickButton(en ? 'Tools' : '工具', true);
  await settle(() => menuState(true));
  await snapshot('02-tools');

  const action = nodes(menu()).find(n => n.attributes?.role === 'menuitem' &&
    text(n).trim() === (en ? 'Query History' : '查询历史'));
  await fireEvent(action, { type: 'click' });
  await settle(() => menuState(false) && drawer() && text(drawer()).includes(en ? 'No results' : '暂无结果'));
  await snapshot('03-history');

  const close = nodes(drawer()).find(n => n.element === 'button' && n.attributes['aria-label'] === (en ? 'Close' : '关闭'));
  await fireEvent(close, { type: 'click' });
  await settle(() => menuState(false) && !drawer() && !find(n => n.attributes?.class?.includes('ndb-drawer-layer')));
  assert.equal(secrets.size, 0);
  await snapshot('04-history-closed');
}

// A Range reads Chromium's actual line breaks, including full-width punctuation
// and unbreakable runs which can extend beyond a very narrow scrollport.
function measureWelcome(content, locale) {
  const viewport = content.querySelector('.ndb-welcome');
  const desc = viewport.querySelector('.ndb-welcome-desc');
  const style = getComputedStyle(desc);
  const bounds = element => {
    const { x, y, width, height } = element.getBoundingClientRect();
    return { x, y, width, height };
  };
  const box = bounds(desc);
  const px = (style, prop) => parseFloat(style[prop]) || 0;
  const availableWidth = box.width - px(style, 'paddingLeft') - px(style, 'paddingRight')
    - px(style, 'borderLeftWidth') - px(style, 'borderRightWidth');
  const lineHeight = px(style, 'lineHeight');
  const range = document.createRange();
  const walker = document.createTreeWalker(desc, NodeFilter.SHOW_TEXT);
  const graphemes = new Intl.Segmenter(locale, { granularity: 'grapheme' });
  const lines = [];
  const punctuation = [];
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    for (const { segment, index } of graphemes.segment(node.data)) {
      range.setStart(node, index);
      range.setEnd(node, index + segment.length);
      const { x, y, width, height } = bounds(range);
      if (!width && !segment.trim()) continue;
      let line = lines.at(-1);
      if (!line || y + height / 2 - (line.y + line.height / 2) > lineHeight / 2) {
        line = { x, y, width, height, text: '' };
        lines.push(line);
      }
      line.text += segment;
      line.width = Math.max(line.width, x + width - line.x);
      line.height = Math.max(line.y + line.height, y + height) - Math.min(line.y, y);
      line.y = Math.min(line.y, y);
      if (/[、。，,.]/u.test(segment)) punctuation.push({ text: segment, line: lines.length, x, y, width });
    }
  }
  for (const line of lines) {
    line.text = line.text.trim();
    line.remainingWidth = availableWidth - line.width;
  }
  const plain = text => text.replace(/\s/gu, '');
  if (!(availableWidth > 0) || Math.abs(lines.length * lineHeight - box.height) > 0.5 ||
      plain(lines.map(line => line.text).join('')) !== plain(desc.innerText))
    throw Error('Incomplete welcome lines: ' + JSON.stringify({ box, lineHeight, lines }));

  const v = getComputedStyle(viewport);
  const fields = ['maxWidth', 'fontFamily', 'fontSize', 'fontWeight', 'lineHeight', 'wordBreak',
    'lineBreak', 'overflowWrap', 'whiteSpace', 'letterSpacing', 'wordSpacing', 'textSpacingTrim',
    'textAutospace', 'hangingPunctuation'];
  return {
    desc: { ...box, availableWidth, lines, punctuation,
      style: Object.fromEntries(fields.map(field => [field, style[field]])) },
    scroll: {
      padding: v.padding, overflow: v.overflow, gutter: v.scrollbarGutter,
      top: viewport.scrollTop, left: viewport.scrollLeft,
      width: viewport.scrollWidth, height: viewport.scrollHeight,
      clientWidth: viewport.clientWidth, clientHeight: viewport.clientHeight,
      vertical: viewport.scrollHeight > viewport.clientHeight,
      horizontal: viewport.scrollWidth > viewport.clientWidth,
      verticalWidth: viewport.offsetWidth - viewport.clientWidth - px(v, 'borderLeftWidth') - px(v, 'borderRightWidth'),
      horizontalHeight: viewport.offsetHeight - viewport.clientHeight - px(v, 'borderTopWidth') - px(v, 'borderBottomWidth'),
    },
    inner: bounds(viewport.querySelector('.ndb-welcome-inner')),
    hero: bounds(viewport.querySelector('.ndb-welcome-hero')),
    title: bounds(viewport.querySelector('.ndb-welcome-title-row h1')),
    grid: bounds(viewport.querySelector('.ndb-quick-actions')),
    cards: [...viewport.querySelectorAll('.ndb-quick-card, .ndb-empty-card')].map(card => ({
      label: card.querySelector('strong').innerText, ...bounds(card),
    })),
  };
}

// Executed inside the real desktop renderer, including the separately
// mounted menu surface. Each frame is independently rendered from V1.
async function measureHistory(content, popupRoot, locale, stage, events) {
  const en = locale === 'en';
  const menuOpen = stage === '02-tools.json';
  const open = stage === '03-history.json';
  const label = en ? 'Query History & Snippets' : '查询历史与代码片段';
  const anchor = content.getElementById('ndb-topbar-tools-btn');
  const drawer = content.querySelector('.ndb-drawer-layer');
  const menu = document.querySelector('[data-plugin-view-popover]');
  const panel = drawer?.querySelector('[role=dialog]');
  const expect = (ok, what) => {
    if (!ok) throw Error(stage + ': ' + what);
  };
  function rect(node) {
    const { x, y, width, height } = node.getBoundingClientRect();
    expect(x >= 0 && y >= 0 && width > 0 && height > 0 &&
      x + width <= innerWidth && y + height <= innerHeight, 'clipped ' + node.className);
    return { x, y, width, height };
  }
  function measure(node) {
    const s = getComputedStyle(node);
    const fields = ['backgroundColor', 'borderColor', 'borderWidth', 'borderRadius', 'padding',
      'gap', 'color', 'fontFamily', 'fontSize', 'fontWeight', 'lineHeight', 'boxShadow'];
    return { ...rect(node), style: Object.fromEntries(fields.map(k => [k, s[k]])) };
  }
  function control(node, expected) {
    const label = node.getAttribute('aria-label') || node.innerText.trim() || node.placeholder;
    const { x, y, width, height } = rect(node);
    expect(label === expected && !node.disabled, 'wrong control ' + label);
    const hit = node.getRootNode().elementFromPoint(x + width / 2, y + height / 2);
    expect(node.contains(hit), 'covered ' + label);
    return { label, id: node.dataset.netcattyRemoteNode, ...measure(node) };
  }
  await Promise.all([...drawer?.querySelectorAll('img') ?? []].map(icon => icon.decode()));
  await document.fonts.ready;
  await new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)));
  expect(Boolean(menu) === menuOpen && anchor.getAttribute('aria-expanded') === String(menuOpen), 'menu state');
  expect(Boolean(drawer) === open && Boolean(panel) === open, 'drawer state');
  const area = rect(content.querySelector('.ndb-main-area'));
  const main = rect(content.querySelector('.ndb-main-split'));
  const welcome = rect(content.querySelector('.ndb-welcome'));
  const result = { menuOpen, open, area, main, welcome, panel: null, click: null };
  let next;
  if (open) {
    const title = panel.querySelector('h2');
    const subtitle = panel.querySelector('.ndb-drawer-subtitle');
    const empty = panel.querySelector('.ndb-tree-empty');
    const search = panel.querySelector('input');
    const tabs = panel.querySelectorAll('.ndb-segmented button');
    const p = rect(panel);
    expect(!drawer.classList.contains('is-overlay') && p.width === Math.min(400, area.width / 2) &&
      p.y === area.y && p.height === area.height && p.x + p.width === area.x + area.width &&
      main.x + main.width === p.x, 'unexpected placement ' + JSON.stringify({ area, main, p }));
    expect(title.innerText.trim() === label && panel.getAttribute('aria-label') === label, 'title');
    // V1 keeps both the subtitle and the search hint in English in both locales.
    expect(subtitle.innerText.trim() === '0 executed · 0 saved', 'unexpected counts');
    expect(empty.innerText.trim() === (en ? 'No results' : '暂无结果') && search.value === '', 'empty state');
    expect(panel.querySelectorAll('button').length === 3 && tabs.length === 2 &&
      tabs[0].classList.contains('is-active') && !tabs[1].classList.contains('is-active'), 'default tab');
    next = panel.querySelector('header button');
    result.panel = {
      ...measure(panel), header: measure(panel.querySelector('header')), body: measure(panel.querySelector('.ndb-drawer-body')),
      title: { label, ...measure(title) }, subtitle: { label: subtitle.innerText, ...measure(subtitle) },
      close: control(next, en ? 'Close' : '关闭'),
      tabs: [control(tabs[0], en ? 'History (0)' : '历史 (0)'), control(tabs[1], en ? 'Snippets (0)' : '代码片段 (0)')],
      activeTab: 0, search: control(search, 'Search SQL...'), searchBox: measure(panel.querySelector('.ndb-picker-search')),
      empty: { label: empty.innerText, ...measure(empty) },
    };
  } else {
    expect(main.width === area.width, 'workspace width not restored');
    if (menuOpen) {
      next = popupRoot.querySelector('button[role=menuitem]');
      result.item = control(next, en ? 'Query History' : '查询历史');
    } else {
      result.anchor = control(anchor, en ? 'Tools' : '工具');
      if (stage === '01-welcome.json') next = anchor;
    }
  }
  if (next) {
    events.length = 0;
    next.click();
    const clicks = events.filter(event => event.type === 'click');
    expect(clicks.length === 1 && clicks[0].nodeId === next.dataset.netcattyRemoteNode, 'missing click');
    result.click = clicks[0];
  }
  return result;
}

await workbenchReference({
  name: 'history', cases: ['01-welcome', '02-tools', '03-history', '04-history-closed'], clicks: 3,
  scope: 'V1 disconnected welcome, Tools, empty query history and restoration by close button',
  route(upstream) {
    const end = upstream.indexOf('  // 2. Open New Connection');
    assert.ok(end > 0);
    return upstream.slice(0, end) + '  await (' + visitHistory.toString() + ')();';
  },
  adaptRenderer(surface, capture) {
    capture = change(capture, 'const pairedLabels = {', `const pairedLabels = {
      '03-history.json': [['New Connection', '新建连接'], ['Query History & Snippets', '查询历史与代码片段']],`);
    capture = change(capture, 'const data = { tree,', 'const data = { stage: file, tree,');
    capture = change(capture, '        const shot = await wc.capturePage();', `
        const checkpoint = meta.findIndex(action => action.snapshot === file.slice(0, -5));
        assert.ok(checkpoint >= 0);
        assert.deepEqual(state.history.click, meta[checkpoint + 1]?.event ?? null);
        const shot = await wc.capturePage();`);
    capture = change(capture, '        writeFileSync(join(output, name), png);', `
        if (state.tools?.popup) {
          const toolsImage = require('electron').nativeImage.createFromBuffer(png);
          (${checkToolsInk.toString()})(toolsImage.toBitmap(), toolsImage.getSize().width, state.tools);
        }
        if (file === '04-history-closed.json') {
          const initial = records.find(r => r.name === theme + '-' + width + '-01-welcome.png');
          assert.deepEqual(state.history.welcome, initial.history.welcome);
          assert.deepEqual(state.welcomeLayout, initial.welcomeLayout);
          assert.equal(hash(png), initial.image, 'Closing the history drawer should restore the welcome screen');
        }
        writeFileSync(join(output, name), png);`);
    surface = change(surface, 'async ({ tree,', 'async ({ stage, tree,');
    surface = change(surface, '  let content;', '  let content, popupRoot; const events = [];');
    surface = change(surface, 'onEvent={() => {}}', 'onEvent={event => events.push(event)}');
    surface = change(surface, 'content ??= shadow;', `{
      if (this.closest('[data-plugin-view-popover]')) popupRoot = shadow;
      else content ??= shadow;
    }`);
    surface = change(surface, '    theme: preset.id,', `
    tools: stage === '03-history.json' ? null :
      await (${measureTools.toString()})(content, popupRoot, locale, stage === '02-tools.json'),
    history: await (${measureHistory.toString()})(content, popupRoot, locale, stage, events),
    welcomeLayout: (${measureWelcome.toString()})(content, locale),
    theme: preset.id,`);
    return { surface, capture };
  },
});
