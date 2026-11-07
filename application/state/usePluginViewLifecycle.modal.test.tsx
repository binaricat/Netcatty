import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';

test('scoped modal requests keep an existing plugin tab and reject duplicate presentation', async () => {
  const dom = new JSDOM('<!doctype html><body><div id="root"></div></body>', { pretendToBeVisual: true, url: 'http://localhost' });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'MutationObserver', 'CustomEvent']) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key)); Object.defineProperty(globalThis, key, { configurable: true, writable: true, value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window] });
  }
  for (const [key, value] of Object.entries({ IS_REACT_ACT_ENVIRONMENT: true, getComputedStyle: dom.window.getComputedStyle.bind(dom.window), requestAnimationFrame: dom.window.requestAnimationFrame.bind(dom.window), cancelAnimationFrame: dom.window.cancelAnimationFrame.bind(dom.window) })) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key)); Object.defineProperty(globalThis, key, { configurable: true, writable: true, value });
  }
  Object.defineProperty(dom.window, 'matchMedia', { value: () => ({ matches: false, addEventListener() {}, removeEventListener() {} }) });
  const tabView = { id: 'com.test.plugin.tab', title: 'Tab', location: 'tab', visible: true };
  const modalView = { id: 'com.test.plugin.modal', title: 'Modal', location: 'modal', visible: true };
  const snapshot = { locale: 'en', plugins: [{ id: 'com.test.plugin', version: '1.0.0', displayName: 'Synthetic plugin', commands: [], keybindings: [], menus: [], settings: [], views: [tabView, modalView] }] };
  Object.assign(dom.window, { netcatty: {
    async getPluginRuntimeStatus() { return { available: true }; },
    async getPluginContributions() { return snapshot; },
    onPluginContributionsChanged() { return () => {}; },
    async setPluginEnvironment() {},
  } });
  const { default: React, act } = await import('react'); const { createRoot } = await import('react-dom/client');
  const { usePluginViewLifecycle } = await import('./usePluginViewLifecycle');
  const { pluginViewTabStore } = await import('./pluginViewTabStore');
  const { publishPluginModalRequest } = await import('./pluginModalRequests');
  let model: ReturnType<typeof usePluginViewLifecycle> | undefined;
  const context = {};
  function Fixture() { model = usePluginViewLifecycle({ locale: 'en', theme: 'light', keybindingContext: context }); return <p>{model.activeView?.view.id}</p>; }
  const root = createRoot(document.getElementById('root')!); const settle = () => new Promise(resolve => setTimeout(resolve, 40));
  try {
    const tab = pluginViewTabStore.open({ pluginId: snapshot.plugins[0].id, pluginName: 'Synthetic plugin', viewId: tabView.id, title: 'Tab' });
    await act(async () => { root.render(<Fixture />); await settle(); }); await act(async () => { await settle(); });
    assert.equal(model?.activeView?.view.id, tabView.id);
    await act(async () => { publishPluginModalRequest({ kind: 'open', viewId: modalView.id, sourceId: 'one' }); await settle(); }); await act(async () => { await settle(); });
    assert.equal(model?.activeView?.view.id, modalView.id);
    await act(async () => { publishPluginModalRequest({ kind: 'open', viewId: 'com.test.plugin.other', sourceId: 'two' }); await settle(); });
    assert.equal(model?.activeView?.view.id, modalView.id);
    await act(async () => { await model?.close(); await settle(); }); await act(async () => { await settle(); });
    assert.ok(pluginViewTabStore.getTab(tab.id), 'modal close must retain its underlying tab');
    assert.equal(model?.activeView?.view.id, tabView.id);
    await act(async () => { publishPluginModalRequest({ kind: 'open', viewId: modalView.id, sourceId: 'one' }); await settle(); }); await act(async () => { await settle(); });
    await act(async () => { publishPluginModalRequest({ kind: 'close', viewId: 'com.test.plugin.other' }); await settle(); }); assert.equal(model?.activeView?.view.id, modalView.id);
    await act(async () => { publishPluginModalRequest({ kind: 'close', viewId: modalView.id }); await settle(); }); await act(async () => { await settle(); });
    assert.equal(model?.activeView?.view.id, tabView.id); assert.ok(pluginViewTabStore.getTab(tab.id));
    await act(async () => { root.unmount(); }); pluginViewTabStore.close(tab.id);
  } finally {
    dom.window.close(); for (const [key, value] of saved) { if (value) Object.defineProperty(globalThis, key, value); else Reflect.deleteProperty(globalThis, key); }
  }
});
