import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';

function installDom() {
  const dom = new JSDOM('<!doctype html><html><body><div id="root"></div></body></html>', {
    pretendToBeVisual: true,
    url: 'http://localhost',
  });
  const previous = new Map<string, PropertyDescriptor | undefined>();
  const install = (key: string, value: unknown) => {
    previous.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value });
  };
  for (const key of [
    'window',
    'document',
    'navigator',
    'HTMLElement',
    'HTMLButtonElement',
    'HTMLInputElement',
    'Element',
    'SVGElement',
    'Node',
    'NodeFilter',
    'MutationObserver',
    'CustomEvent',
    'Event',
    'KeyboardEvent',
    'MouseEvent',
  ]) {
    install(key, key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window]);
  }
  class MockResizeObserver {
    private cb: (entries: unknown[]) => void;
    constructor(cb: (entries: unknown[]) => void) {
      this.cb = cb;
    }
    observe(target: Element) {
      this.cb([
        {
          target,
          borderBoxSize: [{ inlineSize: 960, blockSize: 420 }],
          contentRect: { width: 960, height: 420 },
        },
      ]);
    }
    unobserve() {}
    disconnect() {}
  }
  Object.assign(dom.window, {
    PointerEvent: dom.window.MouseEvent,
    ResizeObserver: MockResizeObserver,
  });
  install('PointerEvent', dom.window.MouseEvent);
  install('ResizeObserver', MockResizeObserver);
  install('getComputedStyle', dom.window.getComputedStyle.bind(dom.window));
  install('requestAnimationFrame', dom.window.requestAnimationFrame.bind(dom.window));
  install('cancelAnimationFrame', dom.window.cancelAnimationFrame.bind(dom.window));
  install('IS_REACT_ACT_ENVIRONMENT', true);
  dom.window.HTMLElement.prototype.getBoundingClientRect = () => new dom.window.DOMRect(0, 0, 960, 420);

  return {
    dom,
    cleanup() {
      dom.window.close();
      for (const [key, descriptor] of previous) {
        if (descriptor) Object.defineProperty(globalThis, key, descriptor);
        else Reflect.deleteProperty(globalThis, key);
      }
    },
  };
}

test('PluginDataGrid header clicks toggle sort on single clicks, ignore double-click second click, and skip non-sortable columns', async () => {
  const env = installDom();
  const { act, useState } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { PluginDataGrid, SORT_CLICK_DEBOUNCE_MS } = await import('./PluginDataGrid');
  type SortState = { column: string; direction: 'asc' | 'desc' } | null;

  const events: Array<{ name: string; detail?: Record<string, unknown> }> = [];
  let resetSort!: () => void;

  function ControlledGrid() {
    const [sort, setSort] = useState<SortState>(null);
    resetSort = () => setSort(null);
    return (
      <PluginDataGrid
        columns={[
          { name: 'email', type: 'varchar' },
          { name: 'payload', type: 'jsonb', sortable: false },
        ]}
        rows={[
          { email: 'alice@example.com', payload: '{}' },
          { email: 'bob@example.com', payload: '{}' },
        ]}
        sort={sort}
        onWidgetEvent={(name, detail) => {
          events.push({ name, detail });
          if (name === 'sortChange' && detail) {
            setSort({
              column: String(detail.column),
              direction: detail.direction === 'desc' ? 'desc' : 'asc',
            });
          }
        }}
      />
    );
  }

  const root = createRoot(document.getElementById('root')!);
  try {
    await act(async () => {
      root.render(<ControlledGrid />);
    });

    const emailBtn = document.querySelector<HTMLButtonElement>('[role="columnheader"][data-col-name="email"] button');
    const payloadBtn = document.querySelector<HTMLButtonElement>('[role="columnheader"][data-col-name="payload"] button');
    assert.ok(emailBtn, 'sortable email header button mounted');
    assert.ok(payloadBtn, 'non-sortable payload header button mounted');
    assert.equal(payloadBtn.disabled, true);

    // 1. Single click (detail 1) -> asc; immediate second detail=1 click is debounced
    await act(async () => {
      emailBtn.dispatchEvent(new env.dom.window.MouseEvent('click', { bubbles: true, cancelable: true, detail: 1 }));
    });
    assert.deepEqual(events, [
      { name: 'sortChange', detail: { column: 'email', direction: 'asc' } },
    ]);
    await act(async () => {
      emailBtn.dispatchEvent(new env.dom.window.MouseEvent('click', { bubbles: true, cancelable: true, detail: 1 }));
    });
    assert.deepEqual(events, [
      { name: 'sortChange', detail: { column: 'email', direction: 'asc' } },
    ]);

    // 2. Genuine later single click after debounce window (detail 1) -> desc
    await new Promise((resolve) => setTimeout(resolve, SORT_CLICK_DEBOUNCE_MS + 30));
    await act(async () => {
      emailBtn.dispatchEvent(new env.dom.window.MouseEvent('click', { bubbles: true, cancelable: true, detail: 1 }));
    });
    assert.deepEqual(events, [
      { name: 'sortChange', detail: { column: 'email', direction: 'asc' } },
      { name: 'sortChange', detail: { column: 'email', direction: 'desc' } },
    ]);

    // 3. Double-click sequence: click (detail 1), click (detail 2), dblclick -> only one sortChange total
    await new Promise((resolve) => setTimeout(resolve, SORT_CLICK_DEBOUNCE_MS + 30));
    events.length = 0;
    await act(async () => {
      resetSort();
    });
    let dblClickBubbled = false;
    document.body.addEventListener('dblclick', () => {
      dblClickBubbled = true;
    }, { once: true });

    const dblClickEvent = new env.dom.window.MouseEvent('dblclick', { bubbles: true, cancelable: true, detail: 2 });
    await act(async () => {
      emailBtn.dispatchEvent(new env.dom.window.MouseEvent('click', { bubbles: true, cancelable: true, detail: 1 }));
      emailBtn.dispatchEvent(new env.dom.window.MouseEvent('click', { bubbles: true, cancelable: true, detail: 2 }));
      emailBtn.dispatchEvent(dblClickEvent);
    });
    assert.deepEqual(events, [
      { name: 'sortChange', detail: { column: 'email', direction: 'asc' } },
    ]);
    assert.equal(dblClickEvent.defaultPrevented, true, 'header dblclick should preventDefault');
    assert.equal(dblClickBubbled, false, 'header dblclick should not bubble out');

    // 4. Non-sortable column emits nothing
    events.length = 0;
    await act(async () => {
      payloadBtn.click();
      payloadBtn.dispatchEvent(new env.dom.window.MouseEvent('click', { bubbles: true, cancelable: true, detail: 1 }));
    });
    assert.deepEqual(events, []);
  } finally {
    await act(async () => {
      root.unmount();
    });
    env.cleanup();
  }
});
