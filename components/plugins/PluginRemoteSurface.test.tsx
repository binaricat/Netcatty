import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';

test('plugin surface forwards its own input and contains malformed updates and render errors', async () => {
  const dom = new JSDOM('<!doctype html><div id="root"></div><input id="host" value="private">', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'ShadowRoot']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });
  let captured: ShadowRoot | undefined;
  const nativeAttach = dom.window.Element.prototype.attachShadow;
  dom.window.Element.prototype.attachShadow = function (options) { captured = nativeAttach.call(this, options) as unknown as ShadowRoot; return captured as unknown as globalThis.ShadowRoot; };
  const { act } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { PluginRemoteSurface } = await import('./PluginRemoteSurface');
  const events: unknown[] = [];
  const tree = { children: [{ id: '1', type: 1, element: 'div', attributes: { class: 'card', style: 'display:grid;gap:8px' }, children: [
    { id: '2', type: 1, element: 'button', attributes: { type: 'button', 'data-netcatty-remote-node': 'forged' }, children: [{ id: '3', type: 3, data: '<b>Hello</b>' }] },
    { id: '4', type: 1, element: 'input', attributes: { type: 'text', value: '' }, children: [] },
  ] }] };
  const root = createRoot(document.getElementById('root')!);
  try {
    await act(async () => { root.render(<PluginRemoteSurface tree={tree} css=".card{color:red}" onEvent={(event) => events.push(event)} />); });
    assert.ok(captured); assert.equal(document.querySelector('[data-plugin-remote-surface]')?.querySelector('button'), null);
    assert.equal(captured!.querySelector('button')?.textContent, '<b>Hello</b>');
    assert.equal(captured!.querySelector('button')?.getAttribute('data-netcatty-remote-node'), '2');
    await act(async () => { captured!.querySelector('button')!.click(); });
    assert.deepEqual(events, [{ nodeId: '2', type: 'click' }]);
    const input = captured!.querySelector('input')!; input.value = 'typed';
    await act(async () => { input.dispatchEvent(new dom.window.Event('input', { bubbles: true })); });
    assert.deepEqual(events.at(-1), { nodeId: '4', type: 'input', value: 'typed', selectionStart: 5, selectionEnd: 5 });
    await act(async () => { document.getElementById('host')!.dispatchEvent(new dom.window.Event('input', { bubbles: true })); });
    assert.equal(events.length, 2);
    await act(async () => { root.render(<PluginRemoteSurface tree={tree} css="@import 'https://bad.example/x';" onEvent={() => {}} />); });
    assert.equal(document.querySelector('[role=alert]')?.textContent, 'Unable to display plugin view.');
    const { registerTerminalFileDropTarget } = await import('../../application/state/terminalFileDrop');
    const dropped: unknown[][] = [];
    const authorizeFileDrop = async () => {};
    const removeTerminal = registerTerminalFileDropTarget('session-1', {
      drop: (...args) => dropped.push(args),
    });
    const dropTree = { children: ['session-1', 'closed-session'].map((id) => (
      { id, type: 1, element: 'div', attributes: { id, 'data-plugin-file-drop': id }, children: [
        { id: `${id}-in`, type: 1, element: 'p', attributes: {}, children: [] },
        { id: `${id}-grid`, type: 1, element: 'div', attributes: { 'data-plugin-widget': 'data-grid', 'data-plugin-widget-props': '{"columns":[],"rows":[]}' }, children: [] },
      ] })) };
    const renderDrop = (authorize?: () => Promise<void>) => act(async () => {
      root.render(<PluginRemoteSurface tree={dropTree} css="" onEvent={(event) => events.push(event)} authorizeFileDrop={authorize} />);
    });
    const area = (id: string) => captured!.querySelector(`#${id}`)!;
    const drag = (target: Element, type: string, types = ['Files']) => {
      const event = new dom.window.Event(type, { bubbles: true, cancelable: true, composed: true });
      const dataTransfer = { types, dropEffect: 'none' };
      Object.defineProperty(event, 'dataTransfer', { value: dataTransfer });
      target.dispatchEvent(event);
      return { dataTransfer, accepted: event.defaultPrevented };
    };
    const isActive = () => area('session-1').hasAttribute('data-plugin-file-drop-active');
    await renderDrop();
    const inside = area('session-1').querySelector('p')!;
    assert.equal(drag(inside, 'drop').accepted, false, 'needs a way to check the permission');
    await renderDrop(authorizeFileDrop);
    const eventsBeforeDrop = events.length;
    assert.equal(area('session-1').hasAttribute('data-plugin-file-drop-ready'), true);
    assert.equal(drag(inside, 'dragover', ['text/plain']).accepted, false);
    assert.equal(drag(area('closed-session'), 'dragover').accepted, false);
    assert.equal(drag(inside, 'dragover').dataTransfer.dropEffect, 'copy');
    assert.equal(isActive(), true);

    // Host widgets live outside the shadow root and are slotted into the area.
    const widget = document.querySelector('[data-plugin-widget-node="session-1-grid"]')!;
    drag(widget, 'dragenter'); drag(inside, 'dragleave');
    assert.equal(isActive(), true, 'moving inside the area keeps it active');
    assert.equal(drag(widget, 'drop').accepted, true);
    assert.equal(isActive(), false);
    drag(inside, 'dragover'); drag(inside, 'dragleave');
    assert.equal(isActive(), false);

    const image = document.getElementById('host')!;
    drag(image, 'dragstart');
    assert.equal(drag(inside, 'drop').accepted, false, 'an image of the page is not a file');
    drag(image, 'mousemove');
    assert.equal(drag(inside, 'dragover').accepted, true, 'a drag that never ended is forgotten');
    drag(inside, 'dragleave');
    image.addEventListener('dragstart', (event) => event.preventDefault(), { once: true });
    drag(image, 'dragstart');
    const drop = drag(inside, 'drop');
    assert.equal(drag(area('closed-session'), 'drop').accepted, false);
    assert.equal(dropped.length, 2);
    assert.deepEqual(dropped[1], [drop.dataTransfer, authorizeFileDrop]);
    assert.equal(events.length, eventsBeforeDrop, 'the plugin is not told about dropped files');
    removeTerminal();
    await act(async () => { root.render(<p />); });
    const optionA = { id: 'a', type: 1, element: 'option', attributes: { selected: '' }, children: [{ id: 'at', type: 3, data: '  First\n option  ' }] };
    const optionB = { id: 'b', type: 1, element: 'option', attributes: {}, children: [{ id: 'bt', type: 3, data: 'Second' }] };
    const controls = { children: [
      { id: 'select', type: 1, element: 'select', attributes: { multiple: '' }, children: [optionA, optionB] },
      { id: 'textarea', type: 1, element: 'textarea', attributes: {}, children: [{ id: 'ta', type: 3, data: 'Hello' }, { id: 'tb', type: 3, data: ' world' }] },
    ] };
    const renderControls = async () => act(async () => root.render(<PluginRemoteSurface tree={{ ...controls }} css="" onEvent={(event) => events.push(event)} />));
    await renderControls();
    const select = captured!.querySelector('select')!;
    assert.deepEqual([...select.selectedOptions].map((option) => option.value), ['First option']);
    assert.equal(captured!.querySelector('textarea')!.value, 'Hello world');
    await act(async () => {
      select.options[0].selected = false; select.options[1].selected = true;
      select.dispatchEvent(new dom.window.Event('change', { bubbles: true }));
    });
    assert.deepEqual(events.at(-1), { nodeId: 'select', type: 'change', value: 'Second', values: ['Second'] });
    optionA.attributes = {} as typeof optionA.attributes;
    optionB.attributes = { selected: '' };
    await renderControls();
    assert.deepEqual([...select.selectedOptions].map((option) => option.value), ['Second'], 'acknowledgement keeps native option text values selected');

    let clicks = 0;
    const renderView = async (nextTree: unknown, viewKey = 'view') => act(async () => root.render(<>
      <PluginRemoteSurface key={viewKey} tree={nextTree} css="" onEvent={() => {}} />
      <button id="canary" onClick={() => clicks++}>Host canary</button>
      <PluginRemoteSurface key="sibling" tree={tree} css="" onEvent={() => {}} />
    </>));
    await renderView(tree);
    await renderView({ children: [{ id: 'bad', type: 1, element: 'input', attributes: {}, children: [{ id: 'text', type: 3, data: 'invalid' }] }] });
    assert.equal(document.querySelectorAll('[data-plugin-remote-surface]').length, 1);
    assert.ok(document.querySelector('[role=alert]'));
    await act(async () => document.getElementById('canary')!.click());
    assert.equal(clicks, 1);
    // Unexpected rendering failures stay within this plugin, including layout effects.
    const originalError = console.error;
    const prevAttach = dom.window.Element.prototype.attachShadow;
    try {
      console.error = () => {};
      dom.window.Element.prototype.attachShadow = () => { throw new Error('Synthetic surface failure'); };
      await renderView(tree, 'broken-surface');
    } finally {
      dom.window.Element.prototype.attachShadow = prevAttach;
      console.error = originalError;
    }
    assert.equal(document.querySelectorAll('[data-plugin-remote-surface]').length, 1);
    assert.ok(document.querySelector('[role=alert]'));
    await act(async () => document.getElementById('canary')!.click());
    assert.equal(clicks, 2);
  } finally {
    await act(async () => { root.unmount(); });
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT'); dom.window.close();
  }
});

test('closed-shadow editing keeps app close shortcuts in Vault, sidebar, tabs and popovers', async () => {
  const dom = new JSDOM('<!doctype html><div id="root"></div>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const [key, value] of Object.entries({ window: dom.window, document: dom.window.document, navigator: dom.window.navigator,
    HTMLElement: dom.window.HTMLElement, Element: dom.window.Element, Node: dom.window.Node, IS_REACT_ACT_ENVIRONMENT: true })) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value });
  }
  dom.window.HTMLElement.prototype.getBoundingClientRect = () => ({ x: 20, y: 20, width: 240, height: 30, top: 20, left: 20, right: 260, bottom: 50, toJSON() {} });
  Object.assign(dom.window, { ResizeObserver: class { observe() {} disconnect() {} } });
  const shadows: ShadowRoot[] = [];
  const nativeAttach = dom.window.Element.prototype.attachShadow;
  dom.window.Element.prototype.attachShadow = function (options) {
    const shadow = nativeAttach.call(this, options); shadows.push(shadow as unknown as ShadowRoot); return shadow;
  };
  const { act } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { PluginRemoteSurface } = await import('./PluginRemoteSurface');
  const { handleGlobalHotkeyKeyDownImpl } = await import('../../application/app/AppHandlers');
  const { isPluginViewEditingTarget, isPluginShortcutEditableEvent } = await import('../../application/state/pluginKeybindings');
  const { matchesKeyBinding } = await import('../../domain/models');
  const { DEFAULT_KEY_BINDINGS } = await import('../../domain/models/keyBindings');
  const actions: string[] = [];
  const capture = (event: KeyboardEvent) => handleGlobalHotkeyKeyDownImpl(() => ({
    HOTKEY_DEBUG: false, closeTabKeyStr: 'Ctrl + W', hotkeyScheme: 'pc', keyBindings: DEFAULT_KEY_BINDINGS, matchesKeyBinding,
    executeHotkeyAction: (action: string) => actions.push(action),
  }), event);
  dom.window.addEventListener('keydown', capture as unknown as EventListener, true);
  const control = (id: string, element: string, attributes = {}) => ({ id, type: 1, element, attributes, children: [] });
  const tree = { children: [control('input', 'input'), control('textarea', 'textarea'), control('anchor', 'button', { id: 'anchor' }),
    { ...control('popover', 'div', { 'data-plugin-popover': 'true', 'data-plugin-anchor': 'anchor', open: '' }), children: [control('pop-input', 'input'), control('pop-textarea', 'textarea')] },
  ] };
  const root = createRoot(document.getElementById('root')!);
  try {
    for (const slot of ['vault-page', 'terminal-sidebar', 'plugin-tab']) {
      shadows.length = 0;
      await act(async () => root.render(<div key={slot} data-plugin-view-slot={slot}><PluginRemoteSurface tree={tree} css="" onEvent={() => {}} /></div>));
      assert.equal(shadows.length, 2, 'includes the portaled popover surface');
      for (const shadow of shadows) {
        for (const element of shadow.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('input,textarea')) {
          await act(async () => element.focus());
          // Native menu IPC sees this same retargeted document.activeElement.
          assert.equal(isPluginViewEditingTarget(document.activeElement), true, `${slot}: ${element.tagName}`);
          let editable = false;
          const observe = (event: Event) => { editable = isPluginShortcutEditableEvent(event); assert.equal(event.target, shadow.host); };
          dom.window.addEventListener('keydown', observe, { once: true });
          await act(async () => element.dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: 'w', code: 'KeyW', ctrlKey: true, bubbles: true, composed: true, cancelable: true })));
          assert.equal(editable, true);
          assert.deepEqual(actions, []);
        }
      }
      await act(async () => (shadows[0].querySelector('button') as HTMLButtonElement).focus());
      assert.equal(isPluginViewEditingTarget(document.activeElement), false, 'focus marker clears when editing ends');
    }
  } finally {
    dom.window.removeEventListener('keydown', capture as unknown as EventListener, true);
    await act(async () => root.unmount()); dom.window.close();
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
  }
});

test('PluginRemoteSurface avoids JSON/form hook work on text and plain elements and preserves unchanged subtrees', async () => {
  const dom = new JSDOM('<!doctype html><div id="root"></div>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'ShadowRoot']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });

  let captured: ShadowRoot | undefined;
  const nativeAttach = dom.window.Element.prototype.attachShadow;
  dom.window.Element.prototype.attachShadow = function (options) {
    captured = nativeAttach.call(this, options) as unknown as ShadowRoot;
    return captured as unknown as globalThis.ShadowRoot;
  };

  const { act } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { PluginRemoteSurface } = await import('./PluginRemoteSurface');

  const stableSubtree = {
    id: 'stable-list',
    type: 1,
    element: 'div',
    attributes: { class: 'list' },
    children: Array.from({ length: 40 }, (_, i) => ({
      id: `row-${i}`,
      type: 1,
      element: 'span',
      attributes: {},
      children: [{ id: `text-${i}`, type: 3, data: `Item ${i}` }],
    })),
  };
  const onEvent = () => {};
  const root = createRoot(document.getElementById('root')!);

  const origStringify = JSON.stringify;
  const origParse = JSON.parse;
  let stringifyCalls = 0;
  let parseCalls = 0;
  JSON.stringify = ((...args: Parameters<typeof JSON.stringify>) => {
    stringifyCalls++;
    return origStringify(...args);
  }) as typeof JSON.stringify;
  JSON.parse = ((...args: Parameters<typeof JSON.parse>) => {
    parseCalls++;
    return origParse(...args);
  }) as typeof JSON.parse;

  try {
    await act(async () => {
      root.render(
        <PluginRemoteSurface
          tree={{
            children: [
              stableSubtree,
              { id: 'comment-1', type: 8, data: 'ignored' },
              { id: 'counter', type: 1, element: 'p', attributes: {}, children: [{ id: 'c-text', type: 3, data: 'Count 0' }] },
              { id: 'input-1', type: 1, element: 'input', attributes: { type: 'text', value: 'hello' }, children: [] },
            ],
          }}
          css=".list{display:grid}"
          onEvent={onEvent}
        />,
      );
    });
    assert.equal(stringifyCalls, 0, 'initial mount of text, plain, and input elements must not invoke JSON.stringify');
    assert.equal(parseCalls, 0, 'initial mount of text, plain, and input elements must not invoke JSON.parse');
    const firstListNode = captured!.querySelector('.list');
    assert.ok(firstListNode);
    assert.equal(captured!.querySelector('p')?.textContent, 'Count 0');
    assert.equal(captured!.querySelector('input')?.value, 'hello');

    await act(async () => {
      root.render(
        <PluginRemoteSurface
          tree={{
            children: [
              stableSubtree,
              { id: 'comment-1', type: 8, data: 'ignored' },
              { id: 'counter', type: 1, element: 'p', attributes: {}, children: [{ id: 'c-text', type: 3, data: 'Count 1' }] },
              { id: 'input-1', type: 1, element: 'input', attributes: { type: 'text', value: 'world' }, children: [] },
            ],
          }}
          css=".list{display:grid}"
          onEvent={onEvent}
        />,
      );
    });
    assert.equal(parseCalls, 0, 're-rendering text, plain, and input elements must invoke zero JSON.parse calls');
    assert.equal(captured!.querySelector('.list'), firstListNode, 'unchanged plain subtree preserves DOM identity');
    assert.equal(captured!.querySelector('p')?.textContent, 'Count 1');
    assert.equal(captured!.querySelector('input')?.value, 'world');
  } finally {
    JSON.stringify = origStringify;
    JSON.parse = origParse;
    await act(async () => root.unmount());
    dom.window.close();
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT');
  }
});

test('PluginRemoteSurface forwards dblclick, contextmenu, throttled scroll, cursor popover, and host-rendered widgets', async () => {
  const dom = new JSDOM('<!doctype html><div id="root"></div>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'PointerEvent', 'ShadowRoot']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    const val = key === 'window' ? dom.window : key === 'PointerEvent' ? dom.window.MouseEvent : dom.window[key as keyof typeof dom.window];
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: val });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });
  Object.assign(dom.window, {
    ResizeObserver: class {
      private cb: (entries: unknown[]) => void;
      constructor(cb: (entries: unknown[]) => void) { this.cb = cb; }
      observe(target: Element) {
        this.cb([{ target, borderBoxSize: [{ inlineSize: 800, blockSize: 600 }], contentRect: { width: 800, height: 600 } }]);
      }
      unobserve() {}
      disconnect() {}
    },
    PointerEvent: dom.window.MouseEvent,
  });
  dom.window.HTMLElement.prototype.getBoundingClientRect = () => ({
    x: 100, y: 50, width: 800, height: 600, top: 50, left: 100, right: 900, bottom: 650, toJSON() {},
  });

  const shadows: ShadowRoot[] = [];
  const nativeAttach = dom.window.Element.prototype.attachShadow;
  dom.window.Element.prototype.attachShadow = function (options) {
    const s = nativeAttach.call(this, options);
    shadows.push(s as unknown as ShadowRoot);
    return s;
  };

  const { act } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { PluginRemoteSurface } = await import('./PluginRemoteSurface');

  const events: Array<Record<string, unknown>> = [];
  const gridProps = {
    columns: [
      { name: 'id', type: 'int4', primaryKey: true },
      { name: 'name', type: 'varchar', nullable: true },
    ],
    rows: [
      { id: 1, name: 'Alice' },
      { id: 2, name: null },
    ],
    dirtyCells: { '0:name': 'Alicia' },
    editable: true,
  };
  const erProps = {
    tables: [
      { name: 'users', columns: [{ name: 'id', type: 'int', isPk: true }] },
      { name: 'orders', columns: [{ name: 'id', type: 'int', isPk: true }, { name: 'user_id', type: 'int', isFk: true }] },
    ],
    relations: [{ fromTable: 'orders', fromColumn: 'user_id', toTable: 'users', toColumn: 'id' }],
  };
  const tree = {
    children: [
      {
        id: 'scroller',
        type: 1,
        element: 'div',
        attributes: { class: 'list' },
        children: [{ id: 'item', type: 1, element: 'button', attributes: { type: 'button' }, children: [{ id: 'it', type: 3, data: 'Row' }] }],
      },
      {
        id: 'ctx-popover',
        type: 1,
        element: 'div',
        attributes: {
          'data-plugin-popover': 'true',
          'data-plugin-anchor-x': '120',
          'data-plugin-anchor-y': '80',
          'data-plugin-popover-width': '260',
          'data-plugin-popover-max-height': '320',
          open: '',
        },
        children: [{ id: 'pop-item', type: 1, element: 'span', attributes: {}, children: [{ id: 'pt', type: 3, data: 'Menu' }] }],
      },
      {
        id: 'split',
        type: 1,
        element: 'div',
        attributes: {
          'data-plugin-widget': 'split-pane',
          'data-plugin-widget-props': JSON.stringify({ direction: 'horizontal', initialSize: 220, minSize: 120, maxSize: 400 }),
        },
        children: [
          { id: 'pane-a', type: 1, element: 'div', attributes: {}, children: [{ id: 'pa', type: 3, data: 'Left' }] },
          { id: 'pane-b', type: 1, element: 'div', attributes: {}, children: [{ id: 'pb', type: 3, data: 'Right' }] },
        ],
      },
      {
        id: 'grid',
        type: 1,
        element: 'div',
        attributes: { 'data-plugin-widget': 'data-grid', 'data-plugin-widget-props': JSON.stringify(gridProps) },
        children: [],
      },
      {
        id: 'er',
        type: 1,
        element: 'div',
        attributes: { 'data-plugin-widget': 'er-canvas', 'data-plugin-widget-props': JSON.stringify(erProps) },
        children: [],
      },
    ],
  };

  const root = createRoot(document.getElementById('root')!);
  try {
    await act(async () => {
      root.render(<PluginRemoteSurface tree={tree} css="" onEvent={(e) => events.push(e as unknown as Record<string, unknown>)} />);
    });

    const mainShadow = shadows[0];
    assert.ok(mainShadow, 'main shadow mounted');

    // 1. dblclick & contextmenu with surface-relative coordinates + preventDefault
    const btn = mainShadow.querySelector('button')!;
    const ctxEvent = new dom.window.MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 250, clientY: 170 });
    await act(async () => {
      btn.dispatchEvent(new dom.window.MouseEvent('dblclick', { bubbles: true, cancelable: true, clientX: 180, clientY: 90 }));
      btn.dispatchEvent(ctxEvent);
    });
    assert.equal(ctxEvent.defaultPrevented, true, 'contextmenu must call preventDefault');
    assert.deepEqual(events[0], { nodeId: 'item', type: 'dblclick', x: 80, y: 40 });
    assert.deepEqual(events[1], { nodeId: 'item', type: 'contextmenu', x: 150, y: 120 });

    // 2. throttled scroll
    const scroller = mainShadow.querySelector('.list') as HTMLElement;
    scroller.scrollTop = 140;
    scroller.scrollLeft = 20;
    await act(async () => {
      scroller.dispatchEvent(new dom.window.Event('scroll', { bubbles: false }));
      await new Promise((resolve) => setTimeout(resolve, 90));
    });
    const scrollEvt = events.find((e) => e.type === 'scroll');
    assert.ok(scrollEvt, 'scroll event emitted');
    assert.equal(scrollEvt!.scrollTop, 140);
    assert.equal(scrollEvt!.scrollLeft, 20);

    // 3. cursor-anchored popover positioned within surface bounds with custom width & maxHeight
    const popoverEl = document.querySelector('[data-plugin-view-popover]') as HTMLElement | null;
    assert.ok(popoverEl, 'cursor-anchored popover rendered');
    assert.equal(popoverEl!.style.width, '260px');
    assert.equal(popoverEl!.style.maxHeight, '320px');
    assert.equal(popoverEl!.style.left, '220px'); // surface.left (100) + anchorX (120)

    // 4. SplitPane rendered inside shadow root with two panes and drag handle
    const splitEl = mainShadow.querySelector('[data-plugin-widget="split-pane"]') as HTMLElement | null;
    assert.ok(splitEl, 'split-pane rendered in shadow root');
    assert.equal(splitEl!.querySelectorAll('[data-split-pane]').length, 2);
    const handle = splitEl!.querySelector('[data-split-handle]') as HTMLElement;
    await act(async () => {
      handle.dispatchEvent(new dom.window.MouseEvent('pointerdown', { bubbles: true, clientX: 220 }));
      dom.window.dispatchEvent(new dom.window.MouseEvent('pointermove', { bubbles: true, clientX: 280 }));
      dom.window.dispatchEvent(new dom.window.MouseEvent('pointerup', { bubbles: true, clientX: 280 }));
    });
    assert.deepEqual(
      events.find((e) => e.nodeId === 'split' && e.widgetEvent === 'resizeEnd'),
      { nodeId: 'split', type: 'widget', widgetEvent: 'resizeEnd', detail: { size: 280, collapsed: false } },
    );

    // 5. DataGrid slotted in Light DOM: renders dirty cell, NULL pill, inline edit & sort
    const gridHost = document.querySelector('[data-plugin-widget-host="data-grid"]') as HTMLElement | null;
    assert.ok(gridHost, 'data-grid slotted in shadow host Light DOM');
    assert.ok(gridHost!.textContent?.includes('Alicia'), 'dirty cell value rendered');
    assert.ok(gridHost!.textContent?.includes('NULL'), 'NULL pill rendered');
    const nameHeaderBtn = gridHost!.querySelector('[data-col-name="name"] button') as HTMLButtonElement;
    await act(async () => { nameHeaderBtn.click(); });
    assert.deepEqual(
      events.find((e) => e.nodeId === 'grid' && e.widgetEvent === 'sortChange'),
      { nodeId: 'grid', type: 'widget', widgetEvent: 'sortChange', detail: { column: 'name', direction: 'asc' } },
    );
    const cell = gridHost!.querySelector('[role="gridcell"][data-row-index="0"][data-col-name="name"]') as HTMLElement;
    await act(async () => {
      cell.dispatchEvent(new dom.window.MouseEvent('dblclick', { bubbles: true }));
    });
    const editorInput = cell.querySelector('input') as HTMLInputElement;
    assert.ok(editorInput, 'double-click opens inline cell editor');
    await act(async () => {
      const setter = Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'value')!.set!;
      setter.call(editorInput, 'Bob');
      editorInput.dispatchEvent(new dom.window.Event('input', { bubbles: true }));
    });
    await act(async () => {
      editorInput.dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    });
    assert.deepEqual(
      events.find((e) => e.nodeId === 'grid' && e.widgetEvent === 'cellEdit'),
      { nodeId: 'grid', type: 'widget', widgetEvent: 'cellEdit', detail: { rowIndex: 0, colName: 'name', value: 'Bob', isNull: false } },
    );

    // 6. ER Canvas slotted in Light DOM: renders tables + FK curve + emits tableClick
    const erHost = document.querySelector('[data-plugin-widget-host="er-canvas"]') as HTMLElement | null;
    assert.ok(erHost, 'er-canvas slotted in shadow host Light DOM');
    const usersCard = erHost!.querySelector('[data-er-table="users"]') as Element | null;
    assert.ok(usersCard, 'users table card rendered');
    await act(async () => {
      usersCard!.dispatchEvent(new dom.window.MouseEvent('pointerdown', { bubbles: true, button: 0, clientX: 10, clientY: 10 }));
      dom.window.dispatchEvent(new dom.window.MouseEvent('pointerup', { bubbles: true, button: 0, clientX: 10, clientY: 10 }));
    });
    assert.deepEqual(
      events.find((e) => e.nodeId === 'er' && e.widgetEvent === 'tableClick'),
      { nodeId: 'er', type: 'widget', widgetEvent: 'tableClick', detail: { table: 'users' } },
    );
  } finally {
    await act(async () => root.unmount());
    dom.window.close();
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT');
  }
});

test('PluginDataGrid FK jump, hiddenColumns, keyboard shortcuts, and PluginErCanvas double-click + SVG export', async () => {
  const dom = new JSDOM('<!doctype html><div id="root"></div>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'PointerEvent', 'ShadowRoot']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    const val = key === 'window' ? dom.window : key === 'PointerEvent' ? dom.window.MouseEvent : dom.window[key as keyof typeof dom.window];
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: val });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });
  Object.assign(dom.window, {
    ResizeObserver: class {
      private cb: (entries: unknown[]) => void;
      constructor(cb: (entries: unknown[]) => void) { this.cb = cb; }
      observe(target: Element) {
        this.cb([{ target, borderBoxSize: [{ inlineSize: 800, blockSize: 600 }], contentRect: { width: 800, height: 600 } }]);
      }
      unobserve() {}
      disconnect() {}
    },
    PointerEvent: dom.window.MouseEvent,
  });
  dom.window.HTMLElement.prototype.getBoundingClientRect = () => ({
    x: 0, y: 0, width: 800, height: 600, top: 0, left: 0, right: 800, bottom: 600, toJSON() {},
  });

  const shadows: ShadowRoot[] = [];
  const nativeAttach = dom.window.Element.prototype.attachShadow;
  dom.window.Element.prototype.attachShadow = function (options) {
    const s = nativeAttach.call(this, options);
    shadows.push(s as unknown as ShadowRoot);
    return s;
  };

  const { act } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { PluginRemoteSurface } = await import('./PluginRemoteSurface');

  const events: Array<Record<string, unknown>> = [];
  const gridProps = {
    columns: [
      { name: 'id', type: 'int4', primaryKey: true },
      { name: 'customer_id', type: 'int4', foreignKey: { table: 'customers', column: 'id', schema: 'public' } },
      { name: 'secret_col', type: 'text' },
    ],
    hiddenColumns: ['secret_col'],
    rows: [[10, 42, 'hidden-val']],
    editable: true,
  };
  const roGridProps = {
    columns: [{ name: 'id', type: 'int4' }],
    rows: [{ id: 99 }],
    editable: false,
  };
  const erProps = {
    tables: [
      { name: 'customers', schema: 'public', columns: [{ name: 'id', type: 'integer', isPk: true }, { name: 'created_at', type: 'timestamp with time zone' }] },
      { name: 'orders', schema: 'public', columns: [{ name: 'id', type: 'integer', isPk: true }, { name: 'customer_id', type: 'integer', isFk: true }] },
    ],
    relations: [{ fromTable: 'public.orders', fromColumn: 'customer_id', toTable: 'public.customers', toColumn: 'id', onDelete: 'CASCADE' }],
  };
  const tree = {
    children: [
      { id: 'surface-btn', type: 1, element: 'button', attributes: { type: 'button' }, children: [{ id: 'sbt', type: 3, data: 'Btn' }] },
      { id: 'grid', type: 1, element: 'div', attributes: { 'data-plugin-widget': 'data-grid', 'data-plugin-widget-props': JSON.stringify(gridProps) }, children: [] },
      { id: 'ro-grid', type: 1, element: 'div', attributes: { 'data-plugin-widget': 'data-grid', 'data-plugin-widget-props': JSON.stringify(roGridProps) }, children: [] },
      { id: 'er', type: 1, element: 'div', attributes: { 'data-plugin-widget': 'er-canvas', 'data-plugin-widget-props': JSON.stringify(erProps) }, children: [] },
    ],
  };

  const root = createRoot(document.getElementById('root')!);
  try {
    await act(async () => {
      root.render(<PluginRemoteSurface tree={tree} css="" onEvent={(e) => events.push(e as unknown as Record<string, unknown>)} />);
    });

    // Shadow surface prevents default on Cmd+K / Cmd+S
    const btn = shadows[0].querySelector('button')!;
    const modK = new dom.window.KeyboardEvent('keydown', { key: 'k', metaKey: true, bubbles: true, cancelable: true });
    await act(async () => { btn.dispatchEvent(modK); });
    assert.equal(modK.defaultPrevented, true, 'Cmd+K inside shadow surface must preventDefault');

    // DataGrid: hiddenColumns excludes secret_col while preserving values
    const gridHost = document.querySelector('[data-plugin-widget-node="grid"]') as HTMLElement;
    assert.equal(gridHost.querySelector('[data-col-name="secret_col"]'), null, 'hidden column must not render');
    const fkCell = gridHost.querySelector('[role="gridcell"][data-row-index="0"][data-col-name="customer_id"]') as HTMLElement;
    assert.ok(fkCell, 'customer_id FK cell rendered');
    const jumpBtn = fkCell.querySelector('[data-fk-jump]') as HTMLButtonElement;
    assert.ok(jumpBtn, 'FK jump button rendered');
    await act(async () => { jumpBtn.click(); });
    assert.deepEqual(
      events.find((e) => e.nodeId === 'grid' && e.widgetEvent === 'fkJump'),
      { nodeId: 'grid', type: 'widget', widgetEvent: 'fkJump', detail: { rowIndex: 0, colName: 'customer_id', value: 42, targetTable: 'customers', targetColumn: 'id', targetSchema: 'public' } },
    );

    // Select FK cell then press Cmd+C -> cellCopy, Delete -> cellEdit NULL, Cmd+Z -> shortcut mod+z
    await act(async () => { fkCell.click(); });
    const gridRoot = gridHost.querySelector('[data-plugin-data-grid]') as HTMLElement;
    await act(async () => {
      gridRoot.dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: 'c', metaKey: true, bubbles: true, cancelable: true }));
      gridRoot.dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: 'Delete', bubbles: true, cancelable: true }));
      gridRoot.dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: 'z', metaKey: true, bubbles: true, cancelable: true }));
    });
    assert.deepEqual(
      events.find((e) => e.nodeId === 'grid' && e.widgetEvent === 'cellCopy'),
      { nodeId: 'grid', type: 'widget', widgetEvent: 'cellCopy', detail: { text: '42', rowIndex: 0, colName: 'customer_id', rowIndices: [0] } },
    );
    assert.deepEqual(
      events.find((e) => e.nodeId === 'grid' && e.widgetEvent === 'cellEdit'),
      { nodeId: 'grid', type: 'widget', widgetEvent: 'cellEdit', detail: { rowIndex: 0, colName: 'customer_id', value: null, isNull: true } },
    );
    assert.deepEqual(
      events.find((e) => e.nodeId === 'grid' && e.widgetEvent === 'shortcut'),
      { nodeId: 'grid', type: 'widget', widgetEvent: 'shortcut', detail: { shortcut: 'mod+z' } },
    );

    // Non-editable grid double-click emits cellDoubleClick
    const roHost = document.querySelector('[data-plugin-widget-node="ro-grid"]') as HTMLElement;
    const roCell = roHost.querySelector('[role="gridcell"][data-row-index="0"][data-col-name="id"]') as HTMLElement;
    await act(async () => { roCell.dispatchEvent(new dom.window.MouseEvent('dblclick', { bubbles: true })); });
    assert.deepEqual(
      events.find((e) => e.nodeId === 'ro-grid' && e.widgetEvent === 'cellDoubleClick'),
      { nodeId: 'ro-grid', type: 'widget', widgetEvent: 'cellDoubleClick', detail: { rowIndex: 0, colName: 'id', value: 99 } },
    );

    // ER Canvas: abbreviated type, tableDoubleClick, Export SVG
    const erHost = document.querySelector('[data-plugin-widget-node="er"]') as HTMLElement;
    assert.ok(erHost.textContent?.includes('timestamptz'), 'verbose PG timestamp abbreviated to timestamptz');
    const ordersCard = erHost.querySelector('[data-er-table="orders"]') as Element;
    await act(async () => { ordersCard.dispatchEvent(new dom.window.MouseEvent('dblclick', { bubbles: true })); });
    assert.deepEqual(
      events.find((e) => e.nodeId === 'er' && e.widgetEvent === 'tableDoubleClick'),
      { nodeId: 'er', type: 'widget', widgetEvent: 'tableDoubleClick', detail: { table: 'orders', schema: 'public' } },
    );
    const exportBtn = erHost.querySelector('[data-er-export-svg]') as HTMLButtonElement;
    await act(async () => { exportBtn.click(); });
    const exportEvt = events.find((e) => e.nodeId === 'er' && e.widgetEvent === 'exportSvg');
    assert.ok(exportEvt, 'exportSvg event emitted');
    assert.match(String((exportEvt!.detail as { svg: string }).svg), /^<svg xmlns="http:\/\/www\.w3\.org\/2000\/svg"/);

    // Host global hotkey handler yields Cmd+K (commandPalette) to active plugin surface while keeping Cmd+J (quickSwitch)
    const { handleGlobalHotkeyKeyDownImpl } = await import('../../application/app/AppHandlers');
    const { matchesKeyBinding } = await import('../../domain/models');
    const { DEFAULT_KEY_BINDINGS } = await import('../../domain/models/keyBindings');
    const hostActions: string[] = [];
    const onGlobalKey = (event: KeyboardEvent) => handleGlobalHotkeyKeyDownImpl(() => ({
      HOTKEY_DEBUG: false,
      closeTabKeyStr: '⌘ + W',
      hotkeyScheme: 'mac',
      keyBindings: DEFAULT_KEY_BINDINGS,
      matchesKeyBinding,
      executeHotkeyAction: (action: string) => hostActions.push(action),
    }), event);
    dom.window.addEventListener('keydown', onGlobalKey as unknown as EventListener, true);
    try {
      await act(async () => {
        gridRoot.dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: 'k', code: 'KeyK', metaKey: true, bubbles: true, cancelable: true }));
      });
      assert.deepEqual(hostActions, [], 'host commandPalette must not hijack Cmd+K inside plugin surface');
      assert.ok(
        events.some((e) => e.nodeId === 'grid' && e.widgetEvent === 'shortcut' && (e.detail as { shortcut?: string })?.shortcut === 'mod+k'),
        'Cmd+K reaches plugin DataGrid as mod+k shortcut',
      );
      await act(async () => {
        gridRoot.dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: 'j', code: 'KeyJ', metaKey: true, bubbles: true, cancelable: true }));
      });
      assert.deepEqual(hostActions, ['quickSwitch'], 'Cmd+J still opens Netcatty Quick Switcher');
    } finally {
      dom.window.removeEventListener('keydown', onGlobalKey as unknown as EventListener, true);
    }
  } finally {
    await act(async () => root.unmount());
    dom.window.close();
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT');
  }
});

test('RemoteImageElement renders a transparent placeholder while loading and never shows a broken img', async () => {
  const dom = new JSDOM('<!doctype html><div id="root"></div>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'ShadowRoot']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });

  const shadows: ShadowRoot[] = [];
  const nativeAttach = dom.window.Element.prototype.attachShadow;
  dom.window.Element.prototype.attachShadow = function (options) {
    const s = nativeAttach.call(this, options);
    shadows.push(s as unknown as ShadowRoot);
    return s;
  };

  const { act } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { PluginRemoteSurface } = await import('./PluginRemoteSurface');

  let resolveImage!: (url: string) => void;
  const loadImage = () => new Promise<string>((resolve) => { resolveImage = resolve; });
  const root = createRoot(document.getElementById('root')!);
  try {
    await act(async () => {
      root.render(
        <PluginRemoteSurface
          tree={{ children: [{ id: 'img1', type: 1, element: 'img', attributes: { src: 'asset:assets/icons/pg.png', alt: 'PostgreSQL' }, children: [] }] }}
          css=""
          loadImage={loadImage}
          onEvent={() => {}}
        />,
      );
    });
    const img = shadows[0]?.querySelector('img');
    assert.ok(img, 'img element rendered');
    assert.equal(img!.getAttribute('data-plugin-image-loading'), 'true');
    assert.match(img!.getAttribute('src') ?? '', /^data:image\/gif;base64,/);
    assert.equal(img!.getAttribute('alt'), '', 'alt text hidden while placeholder loads');

    const resolvedUrl = 'data:image/png;base64,iVBORw0KGgo=';
    await act(async () => {
      resolveImage(resolvedUrl);
      await Promise.resolve();
    });
    assert.equal(img!.getAttribute('data-plugin-image-loading'), null);
    assert.equal(img!.getAttribute('src'), resolvedUrl);
    assert.equal(img!.getAttribute('alt'), 'PostgreSQL');
  } finally {
    await act(async () => root.unmount());
    dom.window.close();
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT');
  }
});

test('PluginDataGrid clears stale editingCell and pending blur timer when insertedRows shrink or row is deleted', async () => {
  const dom = new JSDOM('<!doctype html><div id="root"></div>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'ShadowRoot']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, {
      configurable: true,
      writable: true,
      value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window],
    });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });
  Object.assign(dom.window, {
    ResizeObserver: class {
      private cb: (entries: unknown[]) => void;
      constructor(cb: (entries: unknown[]) => void) { this.cb = cb; }
      observe(target: Element) {
        this.cb([{ target, borderBoxSize: [{ inlineSize: 800, blockSize: 600 }], contentRect: { width: 800, height: 600 } }]);
      }
      unobserve() {}
      disconnect() {}
    },
  });
  dom.window.HTMLElement.prototype.getBoundingClientRect = () => ({
    x: 0, y: 0, width: 800, height: 600, top: 0, left: 0, right: 800, bottom: 600, toJSON() {},
  });

  const { act } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { PluginRemoteSurface } = await import('./PluginRemoteSurface');

  const events: Array<Record<string, unknown>> = [];
  const makeTree = (insertedRows: Array<Record<string, unknown>>, deletedRowIndices: number[] = []) => ({
    children: [
      {
        id: 'grid',
        type: 1,
        element: 'div',
        attributes: {
          'data-plugin-widget': 'data-grid',
          'data-plugin-widget-props': JSON.stringify({
            columns: [
              { name: 'id', type: 'INTEGER', primaryKey: true },
              { name: 'name', type: 'TEXT' },
            ],
            rows: [[1, 'Alice']],
            insertedRows,
            deletedRowIndices,
            editable: true,
          }),
        },
        children: [],
      },
    ],
  });

  const root = createRoot(document.getElementById('root')!);
  try {
    await act(async () => {
      root.render(<PluginRemoteSurface tree={makeTree([{ id: null, name: null }])} css="" onEvent={(e) => events.push(e as unknown as Record<string, unknown>)} />);
    });

    const gridHost = document.querySelector('[data-plugin-widget-node="grid"]') as HTMLElement;
    const insertedNameCell = gridHost.querySelector('[role="gridcell"][data-row-index="1"][data-col-name="name"]') as HTMLElement;
    assert.ok(insertedNameCell, 'inserted row cell rendered');
    await act(async () => {
      insertedNameCell.dispatchEvent(new dom.window.MouseEvent('dblclick', { bubbles: true }));
    });
    const input = gridHost.querySelector('[role="gridcell"][data-row-index="1"][data-col-name="name"] input') as HTMLInputElement;
    assert.ok(input, 'cell input opened on inserted row');
    await act(async () => {
      input.dispatchEvent(new dom.window.FocusEvent('blur', { bubbles: false }));
    });

    // Discard insertedRows immediately after blur and before blurTimeout(0) fires
    await act(async () => {
      root.render(<PluginRemoteSurface tree={makeTree([])} css="" onEvent={(e) => events.push(e as unknown as Record<string, unknown>)} />);
    });
    await act(async () => {
      await new Promise((r) => setTimeout(r, 25));
    });
    assert.equal(
      events.some((e) => e.widgetEvent === 'cellEdit' && (e.detail as { rowIndex?: number })?.rowIndex === 1),
      false,
      'discarding inserted row must cancel pending blur cellEdit for removed row',
    );

    // Re-adding an inserted row must NOT reopen the stale editing input
    await act(async () => {
      root.render(<PluginRemoteSurface tree={makeTree([{ id: null, name: null }])} css="" onEvent={(e) => events.push(e as unknown as Record<string, unknown>)} />);
    });
    assert.equal(
      gridHost.querySelector('[role="gridcell"][data-row-index="1"][data-col-name="name"] input'),
      null,
      're-adding inserted row starts clean without stale editingCell input',
    );
  } finally {
    await act(async () => root.unmount());
    dom.window.close();
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT');
  }
});

test('PluginRemoteSurface forwards pointer gestures with capture/coalescing and wheel zoom without breaking scroll or widgets', async () => {
  const dom = new JSDOM('<!doctype html><div id="root"></div>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'WheelEvent', 'PointerEvent', 'ShadowRoot']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    const val = key === 'window' ? dom.window : key === 'PointerEvent' ? dom.window.MouseEvent : dom.window[key as keyof typeof dom.window];
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: val });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });
  Object.assign(dom.window, {
    ResizeObserver: class {
      private cb: (entries: unknown[]) => void;
      constructor(cb: (entries: unknown[]) => void) { this.cb = cb; }
      observe(target: Element) {
        this.cb([{ target, borderBoxSize: [{ inlineSize: 800, blockSize: 600 }], contentRect: { width: 800, height: 600 } }]);
      }
      unobserve() {}
      disconnect() {}
    },
    PointerEvent: dom.window.MouseEvent,
  });
  dom.window.HTMLElement.prototype.getBoundingClientRect = () => ({
    x: 100, y: 50, width: 800, height: 600, top: 50, left: 100, right: 900, bottom: 650, toJSON() {},
  });

  const capturedPointers: Array<{ target: Element; pointerId: number }> = [];
  const releasedPointers: Array<{ target: Element; pointerId: number }> = [];
  dom.window.HTMLElement.prototype.setPointerCapture = function (pointerId: number) {
    capturedPointers.push({ target: this, pointerId });
  };
  dom.window.HTMLElement.prototype.releasePointerCapture = function (pointerId: number) {
    releasedPointers.push({ target: this, pointerId });
  };

  const shadows: ShadowRoot[] = [];
  const nativeAttach = dom.window.Element.prototype.attachShadow;
  dom.window.Element.prototype.attachShadow = function (options) {
    const s = nativeAttach.call(this, options);
    shadows.push(s as unknown as ShadowRoot);
    return s;
  };

  const makePointerEvent = (
    type: string,
    opts: { clientX: number; clientY: number; pointerId?: number; button?: number; buttons?: number; pointerType?: string; shiftKey?: boolean; composed?: boolean },
  ) => {
    const evt = new dom.window.MouseEvent(type, {
      bubbles: true,
      cancelable: true,
      composed: opts.composed ?? true,
      clientX: opts.clientX,
      clientY: opts.clientY,
      button: opts.button ?? 0,
      buttons: opts.buttons ?? 0,
      shiftKey: opts.shiftKey ?? false,
    });
    if (opts.pointerId !== undefined) Object.defineProperty(evt, 'pointerId', { value: opts.pointerId });
    if (opts.pointerType !== undefined) Object.defineProperty(evt, 'pointerType', { value: opts.pointerType });
    return evt;
  };

  const { act } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { PluginRemoteSurface } = await import('./PluginRemoteSurface');
  const { createDefinitionValidator } = await import('../../electron/plugins/contractValidator.cjs');
  const validateEvent = createDefinitionValidator('HostDrawnViewEvent');

  const events: Array<Record<string, unknown>> = [];
  const gridProps = {
    columns: [{ name: 'id', type: 'int4', primaryKey: true }],
    rows: [{ id: 1 }],
    editable: false,
  };
  const tree = {
    children: [
      {
        id: 'stage',
        type: 1,
        element: 'div',
        attributes: { class: 'graph-stage', style: 'overflow:hidden;touch-action:none' },
        children: [
          {
            id: 'node-1',
            type: 1,
            element: 'button',
            attributes: { type: 'button', class: 'graph-node', style: 'touch-action:none' },
            children: [{ id: 'n1t', type: 3, data: 'Alpha' }],
          },
          {
            id: 'plain-btn',
            type: 1,
            element: 'button',
            attributes: { type: 'button', class: 'plain-btn' },
            children: [{ id: 'pbt', type: 3, data: 'Click me' }],
          },
        ],
      },
      {
        id: 'scroll-box',
        type: 1,
        element: 'div',
        attributes: { class: 'scroll-box', style: 'overflow-y:auto;height:120px' },
        children: [
          { id: 'scroll-row', type: 1, element: 'div', attributes: { class: 'scroll-row' }, children: [{ id: 'srt', type: 3, data: 'Item' }] },
        ],
      },
      {
        id: 'fit-box',
        type: 1,
        element: 'div',
        attributes: { class: 'fit-box', style: 'overflow-y:auto;height:120px' },
        children: [
          { id: 'fit-row', type: 1, element: 'div', attributes: { class: 'fit-row' }, children: [{ id: 'frt', type: 3, data: 'Short' }] },
        ],
      },
      {
        id: 'split',
        type: 1,
        element: 'div',
        attributes: {
          'data-plugin-widget': 'split-pane',
          'data-plugin-widget-props': JSON.stringify({ direction: 'horizontal', initialSize: 200, minSize: 100, maxSize: 400 }),
        },
        children: [
          { id: 'pane-node', type: 1, element: 'div', attributes: { class: 'pane-node' }, children: [{ id: 'pn', type: 3, data: 'Pane' }] },
          { id: 'pane-b', type: 1, element: 'div', attributes: {}, children: [{ id: 'pb', type: 3, data: 'Right' }] },
        ],
      },
      {
        id: 'grid',
        type: 1,
        element: 'div',
        attributes: { 'data-plugin-widget': 'data-grid', 'data-plugin-widget-props': JSON.stringify(gridProps) },
        children: [],
      },
    ],
  };

  const root = createRoot(document.getElementById('root')!);
  const renderSurface = async (settled = true) => {
    await act(async () => {
      root.render(
        <PluginRemoteSurface
          tree={tree}
          css=""
          settled={settled}
          onEvent={(e) => {
            assert.equal(validateEvent(e), true, `Emitted event must satisfy contract schema: ${JSON.stringify(e)} -> ${JSON.stringify(validateEvent.errors)}`);
            events.push(e as unknown as Record<string, unknown>);
          }}
        />,
      );
    });
  };

  try {
    await renderSurface(true);
    const mainShadow = shadows[0]!;
    const stage = mainShadow.querySelector('.graph-stage') as HTMLElement;
    const nodeBtn = mainShadow.querySelector('.graph-node') as HTMLElement;
    const plainBtn = mainShadow.querySelector('.plain-btn') as HTMLElement;
    const scrollBox = mainShadow.querySelector('.scroll-box') as HTMLElement;
    const scrollRow = mainShadow.querySelector('.scroll-row') as HTMLElement;
    const fitBox = mainShadow.querySelector('.fit-box') as HTMLElement;
    const fitRow = mainShadow.querySelector('.fit-row') as HTMLElement;
    const paneNode = mainShadow.querySelector('.pane-node') as HTMLElement;
    const splitHandle = mainShadow.querySelector('[data-split-handle]') as HTMLElement;

    // 1. Hover pointermove before any pointerdown must NOT forward
    await act(async () => {
      nodeBtn.dispatchEvent(makePointerEvent('pointermove', { clientX: 150, clientY: 90, pointerId: 3, button: -1, buttons: 0 }));
    });
    assert.equal(events.length, 0, 'idle hover pointermove must not flood plugin IPC');

    // 2. pointerdown -> move (including outside node/surface) -> coalesce -> flush before pointerup
    const downEvt = makePointerEvent('pointerdown', { clientX: 140, clientY: 90, pointerId: 7, button: 0, buttons: 1, pointerType: 'mouse' });
    await act(async () => {
      nodeBtn.dispatchEvent(downEvt);
    });
    assert.equal(downEvt.defaultPrevented, false, 'pointerdown must not preventDefault so focus/click/text-selection remain intact');
    assert.deepEqual(capturedPointers, [{ target: nodeBtn, pointerId: 7 }], 'touch-action:none node engages host pointer capture');
    assert.deepEqual(events.at(-1), {
      nodeId: 'node-1',
      type: 'pointerdown',
      x: 40,
      y: 40,
      pointerId: 7,
      button: 0,
      buttons: 1,
      pointerType: 'mouse',
    });

    // Unchanged coordinate move is skipped; first changed move forwards immediately (leading edge)
    // and rapid subsequent moves outside the surface coalesce and flush right before pointerup.
    await act(async () => {
      dom.window.dispatchEvent(makePointerEvent('pointermove', { clientX: 140, clientY: 90, pointerId: 7, button: -1, buttons: 1, pointerType: 'mouse' }));
      dom.window.dispatchEvent(makePointerEvent('pointermove', { clientX: 200, clientY: 130, pointerId: 7, button: -1, buttons: 1, pointerType: 'mouse', shiftKey: true }));
      dom.window.dispatchEvent(makePointerEvent('pointermove', { clientX: 215, clientY: 140, pointerId: 7, button: -1, buttons: 1, pointerType: 'mouse' }));
      dom.window.dispatchEvent(makePointerEvent('pointermove', { clientX: 80, clientY: 20, pointerId: 7, button: -1, buttons: 1, pointerType: 'mouse' }));
      dom.window.dispatchEvent(makePointerEvent('pointerup', { clientX: 80, clientY: 20, pointerId: 7, button: 0, buttons: 0, pointerType: 'mouse' }));
    });
    assert.deepEqual(releasedPointers, [{ target: nodeBtn, pointerId: 7 }], 'pointer capture released on pointerup');
    assert.deepEqual(events.slice(1), [
      { nodeId: 'node-1', type: 'pointermove', x: 100, y: 80, pointerId: 7, button: -1, buttons: 1, pointerType: 'mouse', shiftKey: true },
      { nodeId: 'node-1', type: 'pointermove', x: -20, y: -30, pointerId: 7, button: -1, buttons: 1, pointerType: 'mouse' },
      { nodeId: 'node-1', type: 'pointerup', x: -20, y: -30, pointerId: 7, button: 0, buttons: 0, pointerType: 'mouse' },
    ]);

    // Moves after pointerup are ignored
    const countAfterUp = events.length;
    await act(async () => {
      dom.window.dispatchEvent(makePointerEvent('pointermove', { clientX: 300, clientY: 300, pointerId: 7, button: -1, buttons: 0 }));
    });
    assert.equal(events.length, countAfterUp);

    // 3. Backpressure via settled={false} holds coalesced pointermove until settled flips true
    events.length = 0;
    await renderSurface(false);
    await act(async () => {
      nodeBtn.dispatchEvent(makePointerEvent('pointerdown', { clientX: 150, clientY: 100, pointerId: 9, button: 0, buttons: 1 }));
      dom.window.dispatchEvent(makePointerEvent('pointermove', { clientX: 190, clientY: 120, pointerId: 9, button: -1, buttons: 1 }));
    });
    assert.deepEqual(events.map((e) => e.type), ['pointerdown'], 'unsettled move waits for acknowledgement');
    await renderSurface(true);
    assert.deepEqual(events.map((e) => ({ type: e.type, x: e.x, y: e.y })), [
      { type: 'pointerdown', x: 50, y: 50 },
      { type: 'pointermove', x: 90, y: 70 },
    ], 'move flushes immediately once settled becomes true');
    await act(async () => {
      dom.window.dispatchEvent(makePointerEvent('pointercancel', { clientX: 95, clientY: 75, pointerId: 9, button: -1, buttons: 0 }));
    });
    assert.equal(events.at(-1)?.type, 'pointercancel');
    assert.equal(events.at(-1)?.nodeId, 'node-1');

    // 4. Plain button does not engage setPointerCapture and still forwards normal click
    events.length = 0;
    const captureCountBeforePlain = capturedPointers.length;
    await act(async () => {
      plainBtn.dispatchEvent(makePointerEvent('pointerdown', { clientX: 120, clientY: 70, pointerId: 11, button: 0, buttons: 1 }));
      plainBtn.dispatchEvent(makePointerEvent('pointerup', { clientX: 120, clientY: 70, pointerId: 11, button: 0, buttons: 0 }));
      plainBtn.click();
    });
    assert.equal(capturedPointers.length, captureCountBeforePlain, 'plain button without touch-action:none skips setPointerCapture');
    assert.deepEqual(events.map((e) => e.type), ['pointerdown', 'pointerup', 'click']);

    // 5. Wheel over non-scrollable remote node prevents default and forwards deltas; rapid ticks coalesce by summing deltas
    events.length = 0;
    const wheel1 = new dom.window.WheelEvent('wheel', {
      bubbles: true,
      cancelable: true,
      clientX: 260,
      clientY: 190,
      deltaX: 0,
      deltaY: -120,
      deltaMode: 0,
      ctrlKey: true,
    });
    const wheel2 = new dom.window.WheelEvent('wheel', {
      bubbles: true,
      cancelable: true,
      clientX: 265,
      clientY: 195,
      deltaX: 4,
      deltaY: -60,
      deltaMode: 0,
      ctrlKey: true,
    });
    const wheel3 = new dom.window.WheelEvent('wheel', {
      bubbles: true,
      cancelable: true,
      clientX: 270,
      clientY: 200,
      deltaX: 6,
      deltaY: -40,
      deltaMode: 0,
      ctrlKey: true,
    });
    await act(async () => {
      stage.dispatchEvent(wheel1);
      stage.dispatchEvent(wheel2);
      stage.dispatchEvent(wheel3);
    });
    assert.equal(wheel1.defaultPrevented, true, 'non-scrollable wheel must preventDefault');
    assert.equal(wheel2.defaultPrevented, true, 'coalesced wheel tick must also preventDefault');
    assert.equal(wheel3.defaultPrevented, true, 'coalesced wheel tick must also preventDefault');
    assert.deepEqual([...events], [
      { nodeId: 'stage', type: 'wheel', x: 160, y: 140, deltaX: 0, deltaY: -120, deltaMode: 0, ctrlKey: true },
    ]);
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 40));
    });
    assert.deepEqual(events.at(-1), {
      nodeId: 'stage',
      type: 'wheel',
      x: 170,
      y: 150,
      deltaX: 10,
      deltaY: -100,
      deltaMode: 0,
      ctrlKey: true,
    });

    // 6. Wheel over scrollable overflow container allows native scroll (no preventDefault, no wheel event)
    events.length = 0;
    Object.defineProperty(scrollBox, 'scrollHeight', { value: 600, configurable: true });
    Object.defineProperty(scrollBox, 'clientHeight', { value: 120, configurable: true });
    const scrollWheel = new dom.window.WheelEvent('wheel', {
      bubbles: true,
      cancelable: true,
      clientX: 200,
      clientY: 150,
      deltaX: 0,
      deltaY: 100,
      deltaMode: 0,
    });
    await act(async () => {
      scrollRow.dispatchEvent(scrollWheel);
    });
    assert.equal(scrollWheel.defaultPrevented, false, 'scrollable overflow ancestor must keep native wheel scrolling');
    assert.equal(events.length, 0, 'wheel over scrollable overflow ancestor must not forward wheel');

    // Non-overflowing overflow:auto container still forwards wheel
    Object.defineProperty(fitBox, 'scrollHeight', { value: 120, configurable: true });
    Object.defineProperty(fitBox, 'clientHeight', { value: 120, configurable: true });
    const fitWheel = new dom.window.WheelEvent('wheel', {
      bubbles: true,
      cancelable: true,
      clientX: 200,
      clientY: 150,
      deltaX: 0,
      deltaY: -80,
      deltaMode: 0,
    });
    await act(async () => {
      fitRow.dispatchEvent(fitWheel);
      await new Promise((resolve) => setTimeout(resolve, 35));
    });
    assert.equal(fitWheel.defaultPrevented, true, 'non-overflowing overflow:auto box forwards wheel');
    assert.equal(events.length, 1);
    assert.equal(events[0].nodeId, 'fit-row');
    assert.equal(events[0].type, 'wheel');

    // 7. touch-action:none canvas inside a scrollable surface host still claims wheel zoom
    events.length = 0;
    const hostDiv = mainShadow.host as HTMLElement;
    hostDiv.style.overflowY = 'auto';
    Object.defineProperty(hostDiv, 'scrollHeight', { value: 1400, configurable: true });
    Object.defineProperty(hostDiv, 'clientHeight', { value: 600, configurable: true });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 35));
    });
    const stageWheelInScrollableHost = new dom.window.WheelEvent('wheel', {
      bubbles: true,
      cancelable: true,
      clientX: 220,
      clientY: 160,
      deltaX: 0,
      deltaY: -90,
      deltaMode: 0,
    });
    await act(async () => {
      nodeBtn.dispatchEvent(stageWheelInScrollableHost);
    });
    assert.equal(stageWheelInScrollableHost.defaultPrevented, true, 'touch-action:none graph node claims wheel even when outer host is scrollable');
    assert.equal(events.at(-1)?.type, 'wheel');
    assert.equal(events.at(-1)?.nodeId, 'node-1');

    // 8. Slotted widget pointer & wheel events are never forwarded as generic plugin events
    events.length = 0;
    const gridHost = document.querySelector('[data-plugin-widget-host="data-grid"]') as HTMLElement;
    const gridCell = gridHost.querySelector('[role="gridcell"]') as HTMLElement;
    const widgetWheel = new dom.window.WheelEvent('wheel', {
      bubbles: true,
      cancelable: true,
      composed: true,
      clientX: 200,
      clientY: 150,
      deltaX: 0,
      deltaY: 120,
      deltaMode: 0,
    });
    await act(async () => {
      gridCell.dispatchEvent(makePointerEvent('pointerdown', { clientX: 200, clientY: 150, pointerId: 21, button: 0, buttons: 1 }));
      gridCell.dispatchEvent(makePointerEvent('pointermove', { clientX: 240, clientY: 170, pointerId: 21, button: -1, buttons: 1 }));
      gridCell.dispatchEvent(makePointerEvent('pointerup', { clientX: 240, clientY: 170, pointerId: 21, button: 0, buttons: 0 }));
      gridCell.dispatchEvent(widgetWheel);
    });
    assert.equal(widgetWheel.defaultPrevented, false, 'slotted widget wheel must not be intercepted by surface');
    assert.equal(
      events.some((e) => ['pointerdown', 'pointermove', 'pointerup', 'wheel'].includes(String(e.type))),
      false,
      'slotted widget pointer and wheel events must not forward as generic surface events',
    );

    // 9. SplitPane handle drag does not forward generic pointer events, while remote nodes inside its panes do
    events.length = 0;
    await act(async () => {
      splitHandle.dispatchEvent(makePointerEvent('pointerdown', { clientX: 200, clientY: 100, pointerId: 31, button: 0, buttons: 1 }));
      dom.window.dispatchEvent(makePointerEvent('pointermove', { clientX: 250, clientY: 100, pointerId: 31, button: -1, buttons: 1 }));
      dom.window.dispatchEvent(makePointerEvent('pointerup', { clientX: 250, clientY: 100, pointerId: 31, button: 0, buttons: 0 }));
    });
    assert.equal(
      events.some((e) => ['pointerdown', 'pointermove', 'pointerup'].includes(String(e.type))),
      false,
      'split-pane handle must not forward generic pointer events',
    );
    assert.ok(events.some((e) => e.nodeId === 'split' && e.widgetEvent === 'resizeEnd'), 'split-pane resize still works');

    events.length = 0;
    await act(async () => {
      paneNode.dispatchEvent(makePointerEvent('pointerdown', { clientX: 160, clientY: 110, pointerId: 32, button: 0, buttons: 1 }));
      dom.window.dispatchEvent(makePointerEvent('pointerup', { clientX: 160, clientY: 110, pointerId: 32, button: 0, buttons: 0 }));
    });
    assert.deepEqual(events.map((e) => ({ nodeId: e.nodeId, type: e.type, x: e.x, y: e.y })), [
      { nodeId: 'pane-node', type: 'pointerdown', x: 60, y: 60 },
      { nodeId: 'pane-node', type: 'pointerup', x: 60, y: 60 },
    ]);

    // 10. Unmounting the surface mid-drag emits pointercancel so a retained plugin session does not stay in a drag.
    events.length = 0;
    await act(async () => {
      nodeBtn.dispatchEvent(makePointerEvent('pointerdown', { clientX: 160, clientY: 110, pointerId: 41, button: 0, buttons: 1, pointerType: 'mouse' }));
    });
    assert.equal(events[0]?.type, 'pointerdown');
    assert.equal(events[0]?.pointerId, 41);
    await act(async () => { root.unmount(); });
    assert.deepEqual(events.at(-1), {
      nodeId: 'node-1',
      type: 'pointercancel',
      x: 60,
      y: 60,
      pointerId: 41,
      button: -1,
      buttons: 0,
    });
  } finally {
    await act(async () => root.unmount());
    dom.window.close();
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT');
  }
});

test('PluginRemoteSurface leaves wheel to a scrollable host-owned popover panel', async () => {
  const { JSDOM } = await import('jsdom');
  const { act } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { PluginRemoteSurface } = await import('./PluginRemoteSurface');
  const dom = new JSDOM('<!doctype html><div id="root"></div>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'WheelEvent', 'ShadowRoot']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    const val = key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window];
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: val });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });
  Object.assign(dom.window, {
    ResizeObserver: class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  });
  dom.window.HTMLElement.prototype.getBoundingClientRect = () => ({
    x: 100, y: 50, width: 800, height: 600, top: 50, left: 100, right: 900, bottom: 650, toJSON() {},
  });
  const shadows: ShadowRoot[] = [];
  const nativeAttach = dom.window.Element.prototype.attachShadow;
  dom.window.Element.prototype.attachShadow = function (options) {
    const s = nativeAttach.call(this, options);
    shadows.push(s as unknown as ShadowRoot);
    return s;
  };

  const events: Array<Record<string, unknown>> = [];
  const root = createRoot(dom.window.document.getElementById('root')!);
  try {
    await act(async () => {
      root.render(
        <PluginRemoteSurface
          tree={{
            children: [
              {
                id: 'menu',
                type: 1,
                element: 'div',
                attributes: {
                  'data-plugin-popover': 'true',
                  'data-plugin-anchor-x': '40',
                  'data-plugin-anchor-y': '20',
                  'data-plugin-popover-width': '240',
                  'data-plugin-popover-max-height': '160',
                  open: '',
                },
                children: [
                  {
                    id: 'row',
                    type: 1,
                    element: 'button',
                    attributes: { type: 'button' },
                    children: [{ id: 'row-t', type: 3, data: 'A tall menu item' }],
                  },
                ],
              },
            ],
          }}
          css=""
          settled={true}
          onEvent={(e) => { events.push(e as unknown as Record<string, unknown>); }}
        />,
      );
    });

    const popover = dom.window.document.querySelector('[data-plugin-view-popover]') as HTMLElement | null;
    assert.ok(popover, 'host-owned popover panel is present');
    popover!.style.overflow = 'auto';
    Object.defineProperty(popover!, 'scrollHeight', { configurable: true, value: 400 });
    Object.defineProperty(popover!, 'clientHeight', { configurable: true, value: 160 });

    const popoverShadow = shadows.find((s) => popover!.contains((s as ShadowRoot).host)) ?? shadows.at(-1);
    const row = popoverShadow!.querySelector('button') as HTMLElement;
    assert.ok(row, 'popover row is present');
    const wheel = new dom.window.WheelEvent('wheel', { bubbles: true, cancelable: true, deltaX: 0, deltaY: 80, deltaMode: 0, clientX: 120, clientY: 80 });
    await act(async () => { row.dispatchEvent(wheel); });
    assert.equal(wheel.defaultPrevented, false, 'scrollable popover panel must keep native wheel scrolling');
    assert.equal(events.some((e) => e.type === 'wheel'), false, 'wheel over a scrollable popover panel must not be forwarded');
  } finally {
    await act(async () => root.unmount());
    dom.window.close();
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT');
  }
});

test('PluginRemoteSurface + hostDom end-to-end round-trip supports node drag, incident edge tracking, background pan, and wheel zoom', async () => {
  const dom = new JSDOM('<!doctype html><div id="host-root"></div>', { url: 'http://localhost', pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLSelectElement', 'HTMLOptionElement', 'HTMLFormElement', 'Node', 'MutationObserver', 'Event', 'MouseEvent', 'WheelEvent', 'PointerEvent', 'CustomEvent', 'ShadowRoot']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    const val = key === 'window' ? dom.window : key === 'PointerEvent' ? dom.window.MouseEvent : dom.window[key as keyof typeof dom.window];
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: val });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', { configurable: true, writable: true, value: true });
  Object.assign(dom.window, { PointerEvent: dom.window.MouseEvent });
  dom.window.HTMLElement.prototype.getBoundingClientRect = () => ({
    x: 40, y: 20, width: 600, height: 400, top: 20, left: 40, right: 640, bottom: 420, toJSON() {},
  });

  // In Electron the visible host renderer and hidden plugin runtime run in separate
  // BrowserWindows. Guard host window capture listeners while forwarding into hostDom
  // so plugin-side synthetic dispatches do not loop back into the host in a shared JSDOM.
  let forwardingToPlugin = false;
  const origAdd = dom.window.addEventListener.bind(dom.window);
  const origRemove = dom.window.removeEventListener.bind(dom.window);
  const wrappedListeners = new WeakMap<EventListenerOrEventListenerObject, EventListener>();
  dom.window.addEventListener = ((type: string, listener: EventListenerOrEventListenerObject, options?: boolean | AddEventListenerOptions) => {
    const capture = typeof options === 'boolean' ? options : Boolean(options?.capture);
    if (type === 'pointermove' || type === 'pointerup' || type === 'pointercancel') {
      const wrapped: EventListener = (evt) => {
        if (capture ? forwardingToPlugin : !forwardingToPlugin) return;
        if (typeof listener === 'function') listener(evt);
        else listener.handleEvent(evt);
      };
      wrappedListeners.set(listener, wrapped);
      return origAdd(type, wrapped, options);
    }
    return origAdd(type, listener, options);
  }) as typeof dom.window.addEventListener;
  dom.window.removeEventListener = ((type: string, listener: EventListenerOrEventListenerObject, options?: boolean | EventListenerOptions) => {
    return origRemove(type, wrappedListeners.get(listener) ?? listener, options);
  }) as typeof dom.window.removeEventListener;

  const shadows: ShadowRoot[] = [];
  const nativeAttach = dom.window.Element.prototype.attachShadow;
  dom.window.Element.prototype.attachShadow = function (options) {
    const s = nativeAttach.call(this, options);
    shadows.push(s as unknown as ShadowRoot);
    return s;
  };

  const { act, useEffect, useRef, useState } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { PluginRemoteSurface } = await import('./PluginRemoteSurface');
  const { createPluginRemoteTree } = await import('../../application/state/pluginRemoteTree');
  const { registerHostReactView } = await import('../../packages/plugin-sdk/src/hostReact');
  const { createDefinitionValidator } = await import('../../electron/plugins/contractValidator.cjs');
  const validateEvent = createDefinitionValidator('HostDrawnViewEvent');

  const remoteTree = createPluginRemoteTree();
  const hostRoot = createRoot(document.getElementById('host-root')!);
  let pluginReceive: (message: unknown) => void = () => {};
  let latestEventId = 0;
  let latestAck = 0;

  const renderHostSurface = () => {
    hostRoot.render(
      <PluginRemoteSurface
        tree={remoteTree.snapshot()}
        css=""
        settled={latestAck >= latestEventId}
        onEvent={(event) => {
          const stamped = { ...event, eventId: ++latestEventId };
          assert.equal(validateEvent(stamped), true, `Host event failed contract schema: ${JSON.stringify(validateEvent.errors)}`);
          forwardingToPlugin = true;
          try {
            pluginReceive({ kind: 'host-ui.event', instanceId: 'e2e-1', event: stamped });
          } finally {
            forwardingToPlugin = false;
          }
        }}
      />,
    );
  };

  const views = {
    onDidReceiveMessage(_id: string, listener: (value: unknown) => void) {
      pluginReceive = listener;
      return { dispose() {} };
    },
    postMessage(_id: string, value: unknown) {
      const msg = value as { kind?: string; mutations?: unknown[]; acknowledgedEvent?: number };
      if (msg.kind !== 'host-ui.update') return;
      if (Array.isArray(msg.mutations) && msg.mutations.length > 0) {
        remoteTree.apply(msg.mutations);
      }
      if (typeof msg.acknowledgedEvent === 'number') {
        latestAck = msg.acknowledgedEvent;
      }
      renderHostSurface();
    },
    getState: async () => undefined,
    setState: async () => {},
    setBadge: async () => {},
  };

  function MiniGraphCanvas() {
    const stageRef = useRef<HTMLDivElement | null>(null);
    const [nodePos, setNodePos] = useState({ x: 80, y: 100 });
    const fixedPos = { x: 280, y: 100 };
    const [viewport, setViewport] = useState({ x: 0, y: 0, zoom: 1 });
    const [dragging, setDragging] = useState(false);
    const dragRef = useRef<{ kind: 'node' | 'pan'; pointerId: number; startX: number; startY: number; originX: number; originY: number } | null>(null);

    useEffect(() => {
      const el = stageRef.current;
      if (!el) return;
      const onWheel = (event: WheelEvent) => {
        event.preventDefault();
        setViewport((prev) => ({
          ...prev,
          zoom: Math.round(prev.zoom * (event.deltaY < 0 ? 1.2 : 0.8) * 100) / 100,
        }));
      };
      el.addEventListener('wheel', onWheel, { passive: false });
      return () => el.removeEventListener('wheel', onWheel);
    }, []);

    // Mirror real canvas window-level drag listeners inside the plugin runtime.
    useEffect(() => {
      if (!dragging) return;
      const onMove = (event: PointerEvent) => {
        const drag = dragRef.current;
        if (!drag || drag.pointerId !== event.pointerId) return;
        if (drag.kind === 'node') {
          setNodePos({ x: drag.originX + (event.clientX - drag.startX), y: drag.originY + (event.clientY - drag.startY) });
        } else {
          setViewport((prev) => ({ ...prev, x: drag.originX + (event.clientX - drag.startX), y: drag.originY + (event.clientY - drag.startY) }));
        }
      };
      const onUp = (event: PointerEvent) => {
        if (dragRef.current?.pointerId === event.pointerId) {
          dragRef.current = null;
          setDragging(false);
        }
      };
      window.addEventListener('pointermove', onMove as unknown as EventListener);
      window.addEventListener('pointerup', onUp as unknown as EventListener);
      return () => {
        window.removeEventListener('pointermove', onMove as unknown as EventListener);
        window.removeEventListener('pointerup', onUp as unknown as EventListener);
      };
    }, [dragging]);

    const edgeLen = Math.round(Math.hypot(fixedPos.x - nodePos.x, fixedPos.y - nodePos.y));

    return (
      <div
        className="e2e-stage"
        ref={stageRef}
        style={{ overflow: 'hidden', touchAction: 'none' }}
        onPointerDown={(e) => {
          if (e.button !== 0) return;
          dragRef.current = { kind: 'pan', pointerId: e.pointerId, startX: e.clientX, startY: e.clientY, originX: viewport.x, originY: viewport.y };
          setDragging(true);
        }}
      >
        <div className="e2e-world" style={{ transform: `translate(${viewport.x}px, ${viewport.y}px) scale(${viewport.zoom})` }}>
          <div className="e2e-edge" style={{ width: `${edgeLen}px`, transform: `translate(${nodePos.x}px, ${nodePos.y}px)` }} />
          <button
            type="button"
            className="e2e-node"
            style={{ touchAction: 'none', transform: `translate(${nodePos.x}px, ${nodePos.y}px)` }}
            onPointerDown={(e) => {
              if (e.button !== 0) return;
              e.stopPropagation();
              dragRef.current = { kind: 'node', pointerId: e.pointerId, startX: e.clientX, startY: e.clientY, originX: nodePos.x, originY: nodePos.y };
              setDragging(true);
            }}
          >
            N1
          </button>
        </div>
      </div>
    );
  }

  const makePointer = (type: string, clientX: number, clientY: number, pointerId: number, button: number, buttons: number) => {
    const evt = new dom.window.MouseEvent(type, { bubbles: true, cancelable: true, composed: true, clientX, clientY, button, buttons });
    Object.defineProperty(evt, 'pointerId', { value: pointerId });
    return evt;
  };

  const registration = registerHostReactView(views as never, 'com.example.e2e-graph', () => <MiniGraphCanvas />);
  try {
    await act(async () => {
      pluginReceive({ kind: 'host-ui.open', instanceId: 'e2e-1' });
      await new Promise((resolve) => setTimeout(resolve, 20));
    });

    const shadow = shadows[0]!;
    const stageEl = shadow.querySelector('.e2e-stage') as HTMLElement;
    const worldEl = shadow.querySelector('.e2e-world') as HTMLElement;
    const edgeEl = shadow.querySelector('.e2e-edge') as HTMLElement;
    const nodeEl = shadow.querySelector('.e2e-node') as HTMLElement;
    assert.equal(nodeEl.style.transform, 'translate(80px, 100px)');
    assert.equal(edgeEl.style.width, '200px');

    // Drag node across the visible host surface (pointermove/up dispatched on host window outside the node)
    await act(async () => {
      nodeEl.dispatchEvent(makePointer('pointerdown', 120, 120, 1, 0, 1));
      await new Promise((resolve) => setTimeout(resolve, 15));
    });
    await act(async () => {
      dom.window.dispatchEvent(makePointer('pointermove', 170, 160, 1, -1, 1));
      await new Promise((resolve) => setTimeout(resolve, 15));
    });
    await act(async () => {
      dom.window.dispatchEvent(makePointer('pointerup', 170, 160, 1, 0, 0));
      await new Promise((resolve) => setTimeout(resolve, 25));
    });

    assert.equal(nodeEl.style.transform, 'translate(130px, 140px)', 'visible host shadow DOM node must move by (+50, +40)');
    assert.equal(edgeEl.style.width, `${Math.round(Math.hypot(280 - 130, 100 - 140))}px`, 'visible host incident edge must follow node');

    // Pan background stage and wheel-zoom
    await act(async () => {
      stageEl.dispatchEvent(makePointer('pointerdown', 300, 200, 2, 0, 1));
      await new Promise((resolve) => setTimeout(resolve, 15));
    });
    await act(async () => {
      dom.window.dispatchEvent(makePointer('pointermove', 340, 230, 2, -1, 1));
      await new Promise((resolve) => setTimeout(resolve, 15));
    });
    await act(async () => {
      dom.window.dispatchEvent(makePointer('pointerup', 340, 230, 2, 0, 0));
      await new Promise((resolve) => setTimeout(resolve, 25));
    });
    const wheelEvt = new dom.window.WheelEvent('wheel', { bubbles: true, cancelable: true, clientX: 250, clientY: 180, deltaX: 0, deltaY: -120, deltaMode: 0 });
    await act(async () => {
      stageEl.dispatchEvent(wheelEvt);
      await new Promise((resolve) => setTimeout(resolve, 25));
    });

    assert.equal(wheelEvt.defaultPrevented, true);
    assert.equal(worldEl.style.transform, 'translate(40px, 30px) scale(1.2)', 'visible host shadow DOM world must pan and wheel-zoom');

    await act(async () => {
      pluginReceive({ kind: 'host-ui.close', instanceId: 'e2e-1' });
    });
  } finally {
    await act(async () => {
      registration.dispose();
      hostRoot.unmount();
    });
    dom.window.close();
    for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT');
  }
});
