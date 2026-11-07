import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { readFileSync } from 'node:fs';

test('modal is a single body portal, occludes native views and retains work on backdrop click', async () => {
  const dom = new JSDOM('<!doctype html><body><div id="root"><button>Open</button><div id="native"></div></div></body>', { pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'HTMLElement', 'Element', 'Node', 'MutationObserver', 'MouseEvent', 'Event']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }
  for (const [key, value] of Object.entries({ IS_REACT_ACT_ENVIRONMENT: true, getComputedStyle: dom.window.getComputedStyle.bind(dom.window) })) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key)); Object.defineProperty(globalThis, key, { configurable: true, writable: true, value });
  }
  const { default: React, act } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { I18nProvider } = await import('../../application/i18n/I18nProvider');
  const { PluginModalShell } = await import('./PluginModalShell');
  const { isPluginViewOccluded } = await import('../../application/state/pluginViewOcclusion');
  const root = createRoot(document.getElementById('root')!); let closed = 0;
  try {
    await act(async () => { root.render(<I18nProvider locale="en"><PluginModalShell title="New" pluginName="Synthetic plugin" close={() => { closed++; }}><button>Save</button></PluginModalShell></I18nProvider>); });
    const portal = document.querySelector('[data-plugin-modal-portal]')!;
    assert.equal(portal.parentElement, document.body); assert.equal(document.querySelectorAll('[role=dialog]').length, 1);
    assert.equal(document.getElementById('root')!.inert, true);
    const native = document.createElement('div'); document.body.append(native);
    assert.equal(isPluginViewOccluded(native), true); native.remove();
    document.querySelector('[data-plugin-modal-backdrop]')!.dispatchEvent(new dom.window.MouseEvent('click', { bubbles: true }));
    assert.equal(closed, 0, 'backdrop keeps unsaved content');
    document.querySelector<HTMLButtonElement>('[aria-label="Close"]')!.click(); assert.equal(closed, 1);
    await act(async () => { root.unmount(); }); assert.equal(document.querySelector('[role=dialog]'), null); assert.equal(document.getElementById('root')!.inert, false);
  } finally {
    dom.window.close(); for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
  }
});

test('main and settings keep their contribution hosts in separate renderer routes', () => {
  const entry = readFileSync(new URL('../../index.tsx', import.meta.url), 'utf8');
  assert.match(entry, /if \(route === 'settings'\)[\s\S]*?<LazySettingsPage/);
  const shell = readFileSync(new URL('../../application/app/AppPluginKeybindingHost.tsx', import.meta.url), 'utf8');
  assert.equal((shell.match(/<PluginContributionHost/g) ?? []).length, 1);
  const settings = readFileSync(new URL('../SettingsPage.tsx', import.meta.url), 'utf8');
  assert.equal((settings.match(/<PluginContributionHost/g) ?? []).length, 1);
});
