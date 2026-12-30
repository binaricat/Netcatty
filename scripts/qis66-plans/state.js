(() => {
  const rect = (el) => { const r = el.getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; };
  const cs = (el, props) => { const s = getComputedStyle(el); const o = {}; for (const p of props) o[p] = s.getPropertyValue(p); return o; };
  const ws = document.querySelector('[data-section="terminal-workspace"]');
  const inner = document.querySelector('[data-section="terminal-workspace-column"] > div');
  const panes = [...document.querySelectorAll('[data-section="terminal-split-pane"]')].map((el) => ({
    sessionId: el.dataset.sessionId,
    focused: el.dataset.focused || null,
    multi: el.dataset.multiPane || null,
    magnified: el.dataset.magnified || null,
    cornerBl: el.dataset.workspaceCornerBl || null,
    cornerBr: el.dataset.workspaceCornerBr || null,
    rect: rect(el),
    style: cs(el, ['position', 'left', 'top', 'width', 'height', 'background-color', 'opacity', 'z-index', 'border-radius', 'box-shadow']),
  }));
  const resizers = [...document.querySelectorAll('[data-section="terminal-split-resizer"]')].map((el) => {
    const bar = el.querySelector('[data-section="terminal-split-resizer-bar"]');
    return {
      dir: el.dataset.splitDirection,
      rect: rect(el),
      style: cs(el, ['cursor', 'background-color', 'z-index']),
      bar: bar ? { rect: rect(bar), style: cs(bar, ['background-color', 'width', 'height', 'transition-property', 'transition-duration']) } : null,
    };
  });
  const tabs = [...document.querySelectorAll('[data-tab-id]')].map((el) => ({
    id: el.dataset.tabId,
    rect: rect(el),
    text: el.textContent.slice(0, 40),
    cls: String(el.className).slice(0, 200),
    draggable: el.getAttribute('draggable'),
    bg: getComputedStyle(el).backgroundColor,
    transform: getComputedStyle(el).transform,
    opacity: getComputedStyle(el).opacity,
    color: getComputedStyle(el).color,
  }));
  const indicator = (() => {
    const el = [...document.querySelectorAll('div')].find((d) => /bg-emerald-600\/35/.test(String(d.className)));
    if (!el) return null;
    return {
      rect: rect(el),
      cls: String(el.className),
      style: cs(el, ['background-color', 'border-top-color', 'border-right-color', 'border-top-width', 'border-style', 'border-radius', 'opacity', 'backdrop-filter', 'transition-property', 'transition-duration', 'transition-timing-function', 'z-index', 'position']),
    };
  })();
  const bodyDivs = [...document.body.children].filter((d) => d.tagName === 'DIV');
  const ghost = (() => {
    const el = bodyDivs.find((d) => getComputedStyle(d).zIndex === '2147483647' && d.style.maxWidth === '220px');
    if (!el) return null;
    return {
      text: el.textContent,
      rect: rect(el),
      style: cs(el, ['position', 'background-color', 'border-top-color', 'border-top-width', 'border-radius', 'box-shadow', 'font-size', 'font-weight', 'padding-top', 'padding-left', 'padding-right', 'padding-bottom', 'max-width', 'color', 'opacity', 'transform']),
    };
  })();
  const insert = (() => {
    const el = bodyDivs.find((d) => getComputedStyle(d).zIndex === '2147483646');
    if (!el) return null;
    return { rect: rect(el), display: getComputedStyle(el).display, style: cs(el, ['background-color', 'border-radius', 'box-shadow', 'width']) };
  })();
  const overlay = (() => {
    const el = document.querySelector('[data-section="terminal-workspace"] .z-30');
    return el ? { rect: rect(el), cls: String(el.className) } : null;
  })();
  const handles = [...document.querySelectorAll('[data-terminal-detach-drag-handle]')].map((el) => ({
    rect: rect(el),
    tag: el.tagName,
    cls: String(el.className).slice(0, 160),
    cursor: getComputedStyle(el).cursor,
    opacity: getComputedStyle(el).opacity,
    text: el.textContent.slice(0, 30),
    pane: el.closest('[data-section="terminal-split-pane"]')?.dataset.sessionId || null,
  }));
  const toolbars = [...document.querySelectorAll('[data-section="terminal-toolbar"]')].map((el) => ({
    rect: rect(el),
    pane: el.closest('[data-section="terminal-split-pane"]')?.dataset.sessionId || null,
  }));
  const mag = (() => {
    const b = document.querySelector('[data-section="pane-magnification-backdrop"]');
    const h = document.querySelector('[data-section="pane-magnification-hint"]');
    return { backdrop: b ? { rect: rect(b), cls: String(b.className) } : null, hint: h ? { rect: rect(h), text: h.textContent } : null };
  })();
  const compose = (() => {
    const el = [...document.querySelectorAll('[data-section]')].find((d) => /compose/i.test(d.dataset.section));
    return el ? { section: el.dataset.section, rect: rect(el) } : null;
  })();
  return {
    ws: ws ? rect(ws) : null,
    inner: inner ? rect(inner) : null,
    panes,
    resizers,
    tabs,
    indicator,
    ghost,
    insert,
    overlay,
    handles,
    toolbars,
    mag,
    compose,
    bodyOverflow: getComputedStyle(document.body).overflow,
    cursor: getComputedStyle(document.body).cursor,
  };
})()
