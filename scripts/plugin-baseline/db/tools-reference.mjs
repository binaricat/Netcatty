// Runs inside the real Electron renderer. Merely finding the text in the
// original serialized tree is insufficient: closed popovers have children too.
export async function measureTools(content, popupRoot, locale, opened) {
  const en = locale === 'en';
  const titles = en
    ? ['Query History', 'Snippets', 'Import Connections', 'Export Connections']
    : ['查询历史', '代码片段', '导入连接', '导出连接'];
  const anchor = content.getElementById('ndb-topbar-tools-btn');
  const panels = document.querySelectorAll('[data-plugin-view-popover]');
  const panel = panels[0];
  function check(ok, message) {
    if (!ok) throw Error('Tools popover: ' + message);
  }
  function bounds(el) {
    const { x, y, width, height } = el.getBoundingClientRect();
    check(x >= 0 && y >= 0 && width > 0 && height > 0 &&
      x + width <= innerWidth && y + height <= innerHeight, 'missing or clipped ' + el.tagName);
    return { x, y, width, height };
  }
  check(anchor?.title === (en ? 'Workbench Tools' : '工作台工具'), 'missing localized button');
  check(anchor.getAttribute('aria-expanded') === String(opened), 'wrong button state');
  function styles(node) {
    const style = getComputedStyle(node);
    const fields = [
      'borderRadius', 'borderColor', 'borderWidth', 'backgroundColor', 'boxShadow',
      'padding', 'margin', 'gap', 'fontFamily', 'fontSize', 'fontWeight', 'lineHeight',
      'fontStyle', 'letterSpacing', 'color', 'textAlign', 'opacity',
    ];
    return Object.fromEntries(fields.map(field => [field, style[field]]));
  }
  const tools = { anchor: bounds(anchor), anchorStyle: styles(anchor), popup: null, items: [] };
  check(panels.length === Number(opened), 'wrong number of mounted menus: ' + panels.length);
  if (!opened) return tools;
  check(popupRoot && panel.contains(popupRoot.host), 'missing nested menu surface');
  const buttons = [...popupRoot.querySelectorAll('[role=menu] button[role=menuitem]')];
  check(buttons.length === titles.length, 'item count ' + buttons.length);
  await Promise.all(buttons.map(button => button.querySelector('img').decode()));
  await document.fonts.ready;
  await new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done())));
  const b = anchor.getBoundingClientRect();
  const p = panel.getBoundingClientRect();
  tools.popup = bounds(panel);
  tools.panelStyle = styles(panel);
  check(parseFloat(tools.panelStyle.borderRadius) > 0, 'missing application corner radius');
  tools.menuStyle = styles(popupRoot.querySelector('[role=menu]'));
  check(p.width === 220 && p.height <= 420, 'size ' + JSON.stringify(tools.popup));
  const left = Math.round(Math.max(8, Math.min(b.left, innerWidth - 8 - p.width)));
  check(p.left === left && p.top === Math.round(b.bottom + 4), 'placement ' + JSON.stringify(tools));
  check(panel.scrollHeight <= panel.clientHeight && panel.scrollWidth <= panel.clientWidth, 'clipped panel');
  let bottom = p.top;
  tools.items = buttons.map((button, i) => {
    const label = button.innerText.trim();
    const rect = button.getBoundingClientRect();
    check(label === titles[i] && !button.disabled, 'unexpected item ' + label);
    check(rect.left >= p.left && rect.right <= p.right && rect.top >= bottom && rect.bottom <= p.bottom,
      'item outside panel or overlapping another item: ' + label);
    const hit = popupRoot.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2);
    check(button.contains(hit), 'covered item ' + label);
    bottom = rect.bottom;
    const span = button.querySelector('span');
    return {
      label, ...bounds(button), icon: bounds(button.querySelector('img')), text: bounds(span),
      style: styles(button), textStyle: styles(span),
    };
  });
  const separator = popupRoot.querySelector('.ndb-menu-sep');
  tools.separator = bounds(separator);
  tools.separatorStyle = styles(separator);
  return tools;
}
