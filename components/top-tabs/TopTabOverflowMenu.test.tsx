import assert from 'node:assert/strict';
import test from 'node:test';
import React from 'react';
import { I18nProvider } from '../../application/i18n/I18nProvider';
import { activeTabStore } from '../../application/state/activeTabStore';
import { createDomRenderer, dispatchDomEvent, installDomEnvironment } from '../test-support/renderReactDom';
import { TopTabOverflowMenu } from './TopTabOverflowMenu';

test('overflow menu selects an existing tab, focuses detached editors and retains the quick switcher', async t => {
  const dom = installDomEnvironment();
  t.after(dom.cleanup);
  const oldElement = Object.getOwnPropertyDescriptor(globalThis, 'Element');
  const oldRaf = Object.getOwnPropertyDescriptor(globalThis, 'requestAnimationFrame');
  Object.defineProperty(globalThis, 'Element', { configurable: true, value: dom.window.Element });
  Object.defineProperty(globalThis, 'requestAnimationFrame', {
    configurable: true, value: (callback: FrameRequestCallback) => setTimeout(() => callback(0), 0),
  });
  t.after(() => {
    if (oldElement) Object.defineProperty(globalThis, 'Element', oldElement);
    else Reflect.deleteProperty(globalThis, 'Element');
    if (oldRaf) Object.defineProperty(globalThis, 'requestAnimationFrame', oldRaf);
    else Reflect.deleteProperty(globalThis, 'requestAnimationFrame');
  });
  const renderer = await createDomRenderer(dom.document);
  const previous = activeTabStore.getActiveTabId();
  let focused = 0;
  let openedSwitcher = 0;
  const tabs = [
    { id: 'vault', label: 'Vaults' },
    { id: 's1', label: 'Test SSH' },
    { id: 'editor:1', label: 'Detached editor', activate: () => { focused++; } },
  ];
  const click = (selector: string) => {
    const element = dom.document.querySelector(selector);
    assert.ok(element, selector);
    return dispatchDomEvent(element, new dom.window.MouseEvent('click', { bubbles: true }));
  };
  try {
    activeTabStore.setActiveTabId('vault');
    await renderer.render(<I18nProvider locale="en">
      <TopTabOverflowMenu getTabs={() => tabs} onOpenQuickSwitcher={() => { openedSwitcher++; }} />
    </I18nProvider>);
    const trigger = 'button[aria-haspopup="menu"]';
    await click(trigger);
    const options = [...dom.document.querySelectorAll('[role="menuitemradio"]')];
    assert.deepEqual(options.map(option => option.textContent), tabs.map(tab => tab.label));
    assert.equal(options[0].getAttribute('aria-checked'), 'true');
    await click('[title="Test SSH"]');
    assert.equal(activeTabStore.getActiveTabId(), 's1');
    assert.equal(dom.document.querySelector('[role="menu"]'), null);

    await click(trigger);
    await click('[title="Detached editor"]');
    assert.equal(focused, 1);
    assert.equal(activeTabStore.getActiveTabId(), 's1');

    await click(trigger);
    await click('[role="menuitem"]');
    assert.equal(openedSwitcher, 1);
    assert.equal(dom.document.querySelector('[role="menu"]'), null);
  } finally {
    await renderer.unmount();
    activeTabStore.setActiveTabId(previous);
  }
});
