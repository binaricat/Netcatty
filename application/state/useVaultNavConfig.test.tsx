import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';

const DB_PLUGIN = 'plugin-vault:com.binaricat.netcatty-database.main' as const;
const MONITOR_PLUGIN = 'plugin-vault:com.binaricat.netcatty-monitor.main' as const;
const OFFICIAL_DB_PLUGIN = 'plugin-vault:com.binaricat.netcatty-database.workbench' as const;
const OFFICIAL_MONITOR_PLUGIN = 'plugin-vault:com.binaricat.netcatty-monitor.workbench' as const;
const DB_PLUGIN_ID = 'com.binaricat.netcatty-database';
const MONITOR_PLUGIN_ID = 'com.binaricat.netcatty-monitor';

test('useVaultNavConfig persists order & visibility, survives cold-start loading, prunes uninstalled plugins, and resets cleanly', async () => {
  const dom = new JSDOM('<!doctype html><div id="root"></div>', { url: 'http://localhost' });
  const previous = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'localStorage', 'StorageEvent', 'CustomEvent', 'Event']) {
    previous.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, {
      configurable: true,
      writable: true,
      value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window],
    });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', {
    configurable: true,
    writable: true,
    value: true,
  });

  const { default: React, act } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { useVaultNavConfig } = await import('./useVaultNavConfig');
  const { STORAGE_KEY_VAULT_NAV_CONFIG } = await import('../../infrastructure/config/storageKeys');

  let model!: ReturnType<typeof useVaultNavConfig>;
  let activePluginIds: (typeof DB_PLUGIN | typeof MONITOR_PLUGIN)[] = [DB_PLUGIN, MONITOR_PLUGIN];
  let installedPluginIds: string[] | undefined = [DB_PLUGIN_ID, MONITOR_PLUGIN_ID];
  let pluginsLoading = false;
  let pluginsAvailable = true;

  function Fixture() {
    model = useVaultNavConfig({
      activePluginIds,
      pluginsLoading,
      pluginsAvailable,
      installedPluginIds,
    });
    return <div />;
  }

  const root = createRoot(document.getElementById('root')!);
  const render = async () => {
    await act(async () => {
      root.render(
        <React.StrictMode>
          <Fixture />
        </React.StrictMode>,
      );
    });
  };

  try {
    await render();
    assert.equal(model.isCustomized, false);
    assert.ok(model.visibleIds.includes(DB_PLUGIN));
    assert.ok(model.visibleIds.includes(MONITOR_PLUGIN));

    // Back-to-back mutations in the same act batch under StrictMode return fresh
    // synchronous configs and preserve both mutations without updater side effects.
    let afterReorder!: ReturnType<typeof model.reorder>;
    let afterHide!: ReturnType<typeof model.setVisible>;
    await act(async () => {
      afterReorder = model.reorder(MONITOR_PLUGIN, 'hosts', 'after');
      afterHide = model.setVisible('logs', false);
    });
    assert.equal(afterReorder.order[1], MONITOR_PLUGIN);
    assert.equal(afterHide.order[1], MONITOR_PLUGIN);
    assert.deepEqual(afterHide.hidden, ['logs']);

    assert.equal(model.visibleIds[1], MONITOR_PLUGIN);
    assert.equal(model.isHidden('logs'), true);
    assert.equal(model.visibleIds.includes('logs'), false);
    assert.equal(model.isCustomized, true);

    // Locked 'hosts' cannot be hidden.
    await act(async () => {
      model.setVisible('hosts', false);
    });
    assert.equal(model.isHidden('hosts'), false);

    // Simulate cold start: unmount, remount with pluginsLoading = true & activePluginIds = [].
    await act(async () => {
      root.unmount();
    });
    const coldRoot = createRoot(document.getElementById('root')!);
    activePluginIds = [];
    installedPluginIds = undefined;
    pluginsLoading = true;
    pluginsAvailable = false;
    await act(async () => {
      coldRoot.render(<Fixture />);
    });
    // Plugin preferences stay preserved in config while loading, but don't show in visibleIds yet.
    assert.equal(model.visibleIds.includes(MONITOR_PLUGIN), false);
    assert.ok(model.config.order.includes(MONITOR_PLUGIN));

    // Plugins finish loading, but DB_PLUGIN was uninstalled.
    activePluginIds = [MONITOR_PLUGIN];
    installedPluginIds = [MONITOR_PLUGIN_ID];
    pluginsLoading = false;
    pluginsAvailable = true;
    await act(async () => {
      coldRoot.render(<Fixture />);
    });
    assert.equal(model.visibleIds[1], MONITOR_PLUGIN, 'custom slot of remaining plugin survives cold start');
    assert.equal(model.config.order.includes(DB_PLUGIN), false, 'uninstalled plugin is pruned cleanly');
    const persisted = JSON.parse(dom.window.localStorage.getItem(STORAGE_KEY_VAULT_NAV_CONFIG) ?? '{}');
    assert.equal(persisted.order.includes(DB_PLUGIN), false, 'pruned plugin is also removed from storage');
    assert.deepEqual(persisted.hidden, ['logs']);

    // Reset restores defaults.
    await act(async () => {
      model.reset();
    });
    assert.equal(model.isCustomized, false);
    assert.equal(model.isHidden('logs'), false);
    assert.equal(model.visibleIds.at(-1), MONITOR_PLUGIN);

    await act(async () => {
      coldRoot.unmount();
    });
  } finally {
    for (const [key, descriptor] of previous) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT');
    dom.window.close();
  }
});

test('useVaultNavConfig preserves saved plugin order when settled with pluginsAvailable=false and restores slots once plugins become available', async () => {
  const dom = new JSDOM('<!doctype html><div id="root"></div>', { url: 'http://localhost' });
  const previous = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'localStorage', 'StorageEvent', 'CustomEvent', 'Event']) {
    previous.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, {
      configurable: true,
      writable: true,
      value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window],
    });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', {
    configurable: true,
    writable: true,
    value: true,
  });

  const { default: React, act } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { useVaultNavConfig } = await import('./useVaultNavConfig');
  const { STORAGE_KEY_VAULT_NAV_CONFIG } = await import('../../infrastructure/config/storageKeys');

  let model!: ReturnType<typeof useVaultNavConfig>;
  let activePluginIds: (typeof OFFICIAL_DB_PLUGIN | typeof OFFICIAL_MONITOR_PLUGIN)[] = [
    OFFICIAL_DB_PLUGIN,
    OFFICIAL_MONITOR_PLUGIN,
  ];
  let pluginsLoading = false;
  let pluginsAvailable: boolean | undefined = true;

  function Fixture() {
    model = useVaultNavConfig({ activePluginIds, pluginsLoading, pluginsAvailable });
    return <div />;
  }

  const root = createRoot(document.getElementById('root')!);

  try {
    await act(async () => {
      root.render(
        <React.StrictMode>
          <Fixture />
        </React.StrictMode>,
      );
    });

    await act(async () => {
      model.reorder(OFFICIAL_MONITOR_PLUGIN, 'hosts', 'after');
      model.setVisible('logs', false);
    });
    assert.equal(model.visibleIds[1], OFFICIAL_MONITOR_PLUGIN);
    assert.equal(model.isHidden('logs'), true);

    await act(async () => {
      root.unmount();
    });

    const restartedRoot = createRoot(document.getElementById('root')!);
    activePluginIds = [];
    pluginsLoading = false;
    pluginsAvailable = false;
    await act(async () => {
      restartedRoot.render(
        <React.StrictMode>
          <Fixture />
        </React.StrictMode>,
      );
    });

    assert.equal(model.visibleIds.includes(OFFICIAL_MONITOR_PLUGIN), false);
    assert.equal(model.visibleIds.includes(OFFICIAL_DB_PLUGIN), false);
    assert.equal(model.config.order[1], OFFICIAL_MONITOR_PLUGIN);
    assert.equal(model.config.order.includes(OFFICIAL_DB_PLUGIN), true);

    const persistedUnavailable = JSON.parse(
      dom.window.localStorage.getItem(STORAGE_KEY_VAULT_NAV_CONFIG) ?? '{}',
    );
    assert.equal(persistedUnavailable.order[1], OFFICIAL_MONITOR_PLUGIN);
    assert.equal(persistedUnavailable.order.includes(OFFICIAL_DB_PLUGIN), true);
    assert.deepEqual(persistedUnavailable.hidden, ['logs']);

    pluginsAvailable = undefined;
    await act(async () => {
      restartedRoot.render(
        <React.StrictMode>
          <Fixture />
        </React.StrictMode>,
      );
    });
    const persistedDefault = JSON.parse(
      dom.window.localStorage.getItem(STORAGE_KEY_VAULT_NAV_CONFIG) ?? '{}',
    );
    assert.equal(persistedDefault.order[1], OFFICIAL_MONITOR_PLUGIN);
    assert.equal(persistedDefault.order.includes(OFFICIAL_DB_PLUGIN), true);

    activePluginIds = [OFFICIAL_DB_PLUGIN, OFFICIAL_MONITOR_PLUGIN];
    pluginsLoading = false;
    pluginsAvailable = true;
    await act(async () => {
      restartedRoot.render(
        <React.StrictMode>
          <Fixture />
        </React.StrictMode>,
      );
    });
    assert.equal(model.visibleIds[1], OFFICIAL_MONITOR_PLUGIN);
    assert.equal(model.visibleIds.includes(OFFICIAL_DB_PLUGIN), true);
    assert.equal(model.isHidden('logs'), true);

    await act(async () => {
      restartedRoot.unmount();
    });
  } finally {
    for (const [key, descriptor] of previous) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT');
    dom.window.close();
  }
});

test('useVaultNavConfig preserves custom plugin order across in-place plugin update gap and prunes only after uninstall', async () => {
  const dom = new JSDOM('<!doctype html><div id="root"></div>', { url: 'http://localhost' });
  const previous = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'localStorage', 'StorageEvent', 'CustomEvent', 'Event']) {
    previous.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, {
      configurable: true,
      writable: true,
      value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window],
    });
  }
  Object.defineProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT', {
    configurable: true,
    writable: true,
    value: true,
  });

  const { default: React, act } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { useVaultNavConfig } = await import('./useVaultNavConfig');
  const { STORAGE_KEY_VAULT_NAV_CONFIG } = await import('../../infrastructure/config/storageKeys');

  let model!: ReturnType<typeof useVaultNavConfig>;
  let activePluginIds: (typeof OFFICIAL_DB_PLUGIN | typeof OFFICIAL_MONITOR_PLUGIN)[] = [
    OFFICIAL_DB_PLUGIN,
    OFFICIAL_MONITOR_PLUGIN,
  ];
  let installedPluginIds: string[] = [DB_PLUGIN_ID, MONITOR_PLUGIN_ID];
  let pluginOwnerByNavId: Record<string, string> = {
    [OFFICIAL_DB_PLUGIN]: DB_PLUGIN_ID,
    [OFFICIAL_MONITOR_PLUGIN]: MONITOR_PLUGIN_ID,
  };
  let pluginsLoading = false;
  let pluginsAvailable = true;

  function Fixture() {
    model = useVaultNavConfig({
      activePluginIds,
      pluginsLoading,
      pluginsAvailable,
      installedPluginIds,
      pluginOwnerByNavId,
    });
    return <div />;
  }

  const root = createRoot(document.getElementById('root')!);
  const render = async () => {
    await act(async () => {
      root.render(
        <React.StrictMode>
          <Fixture />
        </React.StrictMode>,
      );
    });
  };

  try {
    await render();

    await act(async () => {
      model.reorder(OFFICIAL_DB_PLUGIN, 'hosts', 'after');
      model.setVisible('logs', false);
    });
    assert.equal(model.visibleIds[1], OFFICIAL_DB_PLUGIN);
    assert.equal(model.config.order[1], OFFICIAL_DB_PLUGIN);

    // Mid-update gap: beforeActivate disables the plugin while it remains installed.
    activePluginIds = [OFFICIAL_MONITOR_PLUGIN];
    pluginOwnerByNavId = { [OFFICIAL_MONITOR_PLUGIN]: MONITOR_PLUGIN_ID };
    pluginsLoading = false;
    pluginsAvailable = true;
    await render();

    assert.equal(model.visibleIds.includes(OFFICIAL_DB_PLUGIN), false);
    assert.equal(model.config.order[1], OFFICIAL_DB_PLUGIN);
    const persistedDuringGap = JSON.parse(
      dom.window.localStorage.getItem(STORAGE_KEY_VAULT_NAV_CONFIG) ?? '{}',
    );
    assert.equal(persistedDuringGap.order[1], OFFICIAL_DB_PLUGIN);
    assert.deepEqual(persistedDuringGap.hidden, ['logs']);

    // Updated version re-enables and returns the same workbench nav key.
    activePluginIds = [OFFICIAL_DB_PLUGIN, OFFICIAL_MONITOR_PLUGIN];
    pluginOwnerByNavId = {
      [OFFICIAL_DB_PLUGIN]: DB_PLUGIN_ID,
      [OFFICIAL_MONITOR_PLUGIN]: MONITOR_PLUGIN_ID,
    };
    await render();

    assert.equal(model.visibleIds[1], OFFICIAL_DB_PLUGIN);
    assert.equal(model.config.order[1], OFFICIAL_DB_PLUGIN);
    assert.equal(model.isHidden('logs'), true);
    const persistedAfterUpdate = JSON.parse(
      dom.window.localStorage.getItem(STORAGE_KEY_VAULT_NAV_CONFIG) ?? '{}',
    );
    assert.equal(persistedAfterUpdate.order[1], OFFICIAL_DB_PLUGIN);

    // True uninstall removes the plugin from installedPluginIds and prunes its nav slot.
    activePluginIds = [OFFICIAL_MONITOR_PLUGIN];
    installedPluginIds = [MONITOR_PLUGIN_ID];
    pluginOwnerByNavId = { [OFFICIAL_MONITOR_PLUGIN]: MONITOR_PLUGIN_ID };
    await render();

    assert.equal(model.config.order.includes(OFFICIAL_DB_PLUGIN), false);
    const persistedAfterUninstall = JSON.parse(
      dom.window.localStorage.getItem(STORAGE_KEY_VAULT_NAV_CONFIG) ?? '{}',
    );
    assert.equal(persistedAfterUninstall.order.includes(OFFICIAL_DB_PLUGIN), false);
    assert.deepEqual(persistedAfterUninstall.hidden, ['logs']);

    await act(async () => {
      root.unmount();
    });
  } finally {
    for (const [key, descriptor] of previous) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    }
    Reflect.deleteProperty(globalThis, 'IS_REACT_ACT_ENVIRONMENT');
    dom.window.close();
  }
});

test('usePluginVaultPages + useVaultNavConfig preserve custom order across simulated 0.3.5 -> 0.3.6 update', async () => {
  const dom = new JSDOM('<!doctype html><div id="root"></div>', { url: 'http://localhost' });
  const previous = new Map<string, PropertyDescriptor | undefined>();
  for (const key of ['window', 'document', 'navigator', 'localStorage', 'StorageEvent', 'CustomEvent', 'Event']) {
    previous.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, {
      configurable: true,
      writable: true,
      value: key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window],
    });
  }
  for (const [key, value] of Object.entries({
    requestAnimationFrame: (cb: FrameRequestCallback) => setTimeout(() => cb(Date.now()), 0),
    cancelAnimationFrame: (id: number) => clearTimeout(id),
    IS_REACT_ACT_ENVIRONMENT: true,
  })) {
    previous.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value });
  }

  const dbEntry = (version: string) => ({
    id: DB_PLUGIN_ID,
    version,
    displayName: 'Database',
    commands: [],
    keybindings: [],
    menus: [],
    settings: [],
    views: [
      { id: `${DB_PLUGIN_ID}.workbench`, title: 'Database', location: 'vault-page', visible: true },
    ],
  });
  const monitorEntry = {
    id: MONITOR_PLUGIN_ID,
    version: '1.0.0',
    displayName: 'Monitor',
    commands: [],
    keybindings: [],
    menus: [],
    settings: [],
    views: [
      { id: `${MONITOR_PLUGIN_ID}.workbench`, title: 'Monitor', location: 'vault-page', visible: true },
    ],
  };

  let snapshot = { locale: 'en', plugins: [dbEntry('0.3.5'), monitorEntry] };
  let installed = [
    { id: DB_PLUGIN_ID, enabled: true, activeVersion: '0.3.5' },
    { id: MONITOR_PLUGIN_ID, enabled: true, activeVersion: '1.0.0' },
  ];
  const listeners = new Set<() => void>();

  Object.assign(dom.window, {
    netcatty: {
      async getPluginRuntimeStatus() { return { available: true }; },
      async getPluginContributions() { return { ...snapshot, plugins: [...snapshot.plugins] }; },
      async listPlugins() { return [...installed]; },
      onPluginContributionsChanged(cb: () => void) {
        listeners.add(cb);
        return () => { listeners.delete(cb); };
      },
    },
  });

  const { default: React, act, useMemo, useState } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { usePluginVaultPages } = await import('./usePluginVaultPages');
  const { useVaultNavConfig } = await import('./useVaultNavConfig');
  const { STORAGE_KEY_VAULT_NAV_CONFIG } = await import('../../infrastructure/config/storageKeys');

  let nav!: ReturnType<typeof useVaultNavConfig>;

  function Fixture() {
    const [section, setSection] = useState<'hosts' | `plugin-vault:${string}`>('hosts');
    const pluginVault = usePluginVaultPages({ locale: 'en', section, select: setSection });
    const activePluginIds = useMemo(
      () => pluginVault.pages.map((page) => page.key),
      [pluginVault.pages],
    );
    const pluginOwnerByNavId = useMemo(
      () => Object.fromEntries(pluginVault.pages.map((page) => [page.key, page.pluginId])),
      [pluginVault.pages],
    );
    nav = useVaultNavConfig({
      activePluginIds,
      pluginsLoading: pluginVault.contributions.loading,
      pluginsAvailable: pluginVault.contributions.available,
      installedPluginIds: pluginVault.installedPluginIds,
      pluginOwnerByNavId,
    });
    return <div />;
  }

  const root = createRoot(document.getElementById('root')!);
  const settle = () => new Promise((resolve) => setTimeout(resolve, 25));

  try {
    await act(async () => {
      root.render(
        <React.StrictMode>
          <Fixture />
        </React.StrictMode>,
      );
      await settle();
    });
    assert.ok(nav.visibleIds.includes(OFFICIAL_DB_PLUGIN));
    assert.ok(nav.visibleIds.includes(OFFICIAL_MONITOR_PLUGIN));

    await act(async () => {
      nav.reorder(OFFICIAL_DB_PLUGIN, 'hosts', 'after');
      await settle();
    });
    assert.equal(nav.visibleIds[1], OFFICIAL_DB_PLUGIN);

    // beforeActivate disables Database 0.3.5 (still installed) and emits contributions-changed.
    snapshot = { locale: 'en', plugins: [monitorEntry] };
    installed = [
      { id: DB_PLUGIN_ID, enabled: false, activeVersion: '0.3.5' },
      { id: MONITOR_PLUGIN_ID, enabled: true, activeVersion: '1.0.0' },
    ];
    await act(async () => {
      for (const listener of listeners) listener();
      await settle();
    });

    assert.equal(nav.visibleIds.includes(OFFICIAL_DB_PLUGIN), false);
    assert.equal(nav.config.order[1], OFFICIAL_DB_PLUGIN);
    const persistedMidUpdate = JSON.parse(
      dom.window.localStorage.getItem(STORAGE_KEY_VAULT_NAV_CONFIG) ?? '{}',
    );
    assert.equal(persistedMidUpdate.order[1], OFFICIAL_DB_PLUGIN);

    // Database 0.3.6 activates and emits contributions-changed.
    snapshot = { locale: 'en', plugins: [dbEntry('0.3.6'), monitorEntry] };
    installed = [
      { id: DB_PLUGIN_ID, enabled: true, activeVersion: '0.3.6' },
      { id: MONITOR_PLUGIN_ID, enabled: true, activeVersion: '1.0.0' },
    ];
    await act(async () => {
      for (const listener of listeners) listener();
      await settle();
    });

    assert.equal(nav.visibleIds[1], OFFICIAL_DB_PLUGIN);
    assert.equal(nav.config.order[1], OFFICIAL_DB_PLUGIN);

    // Hide Database, then simulate uninstall where plugin-disabled arrives before package removal
    // followed by post-uninstall contributions-changed once listPlugins no longer contains it.
    await act(async () => {
      nav.setVisible(OFFICIAL_DB_PLUGIN, false);
      await settle();
    });
    assert.equal(nav.isHidden(OFFICIAL_DB_PLUGIN), true);

    snapshot = { locale: 'en', plugins: [monitorEntry] };
    installed = [
      { id: DB_PLUGIN_ID, enabled: false, activeVersion: '0.3.6' },
      { id: MONITOR_PLUGIN_ID, enabled: true, activeVersion: '1.0.0' },
    ];
    await act(async () => {
      for (const listener of listeners) listener();
      await settle();
    });
    assert.equal(nav.config.order[1], OFFICIAL_DB_PLUGIN);
    assert.equal(nav.config.hidden.includes(OFFICIAL_DB_PLUGIN), true);

    // Post-uninstall refresh (from onPluginUninstalled) sees DB removed and prunes slot + hidden flag.
    installed = [
      { id: MONITOR_PLUGIN_ID, enabled: true, activeVersion: '1.0.0' },
    ];
    await act(async () => {
      for (const listener of listeners) listener();
      await settle();
    });
    assert.equal(nav.config.order.includes(OFFICIAL_DB_PLUGIN), false);
    assert.equal(nav.config.hidden.includes(OFFICIAL_DB_PLUGIN), false);
    const persistedAfterUninstall = JSON.parse(
      dom.window.localStorage.getItem(STORAGE_KEY_VAULT_NAV_CONFIG) ?? '{}',
    );
    assert.equal(persistedAfterUninstall.order.includes(OFFICIAL_DB_PLUGIN), false);
    assert.equal(persistedAfterUninstall.hidden.includes(OFFICIAL_DB_PLUGIN), false);

    // Reinstalling in the same session restores the page visible by default at the end.
    snapshot = { locale: 'en', plugins: [dbEntry('0.3.6'), monitorEntry] };
    installed = [
      { id: DB_PLUGIN_ID, enabled: true, activeVersion: '0.3.6' },
      { id: MONITOR_PLUGIN_ID, enabled: true, activeVersion: '1.0.0' },
    ];
    await act(async () => {
      for (const listener of listeners) listener();
      await settle();
    });
    assert.equal(nav.visibleIds.includes(OFFICIAL_DB_PLUGIN), true);
    assert.equal(nav.isHidden(OFFICIAL_DB_PLUGIN), false);

    await act(async () => {
      root.unmount();
    });
  } finally {
    for (const [key, descriptor] of previous) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    }
    dom.window.close();
  }
});
