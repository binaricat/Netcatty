import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { JSDOM } from 'jsdom';

import { loadLocaleMessages } from '../../application/i18n/messages.ts';
import type { Workspace } from '../../types';

test('WorkspaceTopTab context menu invokes onRequestAddToWorkspace for the workspace and omits item when absent', async () => {
  await loadLocaleMessages('en');
  const dom = new JSDOM('<!doctype html><html><body><div id="root"></div></body></html>', {
    pretendToBeVisual: true,
    url: 'http://localhost',
  });
  const window = dom.window;
  const previousGlobals = new Map<string, PropertyDescriptor | undefined>();
  const installGlobal = (key: string, value: unknown) => {
    previousGlobals.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, {
      configurable: true,
      writable: true,
      value,
    });
  };

  class ResizeObserverStub {
    observe() {}
    unobserve() {}
    disconnect() {}
  }

  installGlobal('window', window);
  installGlobal('document', window.document);
  installGlobal('navigator', window.navigator);
  installGlobal('localStorage', window.localStorage);
  installGlobal('HTMLElement', window.HTMLElement);
  installGlobal('HTMLInputElement', window.HTMLInputElement);
  installGlobal('HTMLTextAreaElement', window.HTMLTextAreaElement);
  installGlobal('Element', window.Element);
  installGlobal('SVGElement', window.SVGElement);
  installGlobal('Node', window.Node);
  installGlobal('NodeFilter', window.NodeFilter);
  installGlobal('MutationObserver', window.MutationObserver);
  installGlobal('CustomEvent', window.CustomEvent);
  installGlobal('DOMRect', window.DOMRect);
  installGlobal('Event', window.Event);
  installGlobal('KeyboardEvent', window.KeyboardEvent);
  installGlobal('MouseEvent', window.MouseEvent);
  installGlobal('getComputedStyle', window.getComputedStyle.bind(window));
  installGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => setTimeout(() => cb(Date.now()), 0) as unknown as number);
  installGlobal('cancelAnimationFrame', (id: number) => clearTimeout(id));
  installGlobal('ResizeObserver', ResizeObserverStub);
  installGlobal('IS_REACT_ACT_ENVIRONMENT', true);

  const { default: React, act } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { I18nProvider, useI18n } = await import('../../application/i18n/I18nProvider.tsx');
  const { WorkspaceTopTab } = await import('./TopTabItems.tsx');
  const { topTabsAreEqual } = await import('../TopTabs.tsx');

  const { getTerminalSettingsSnapshot, publishTerminalSettingsSnapshot } = await import('../../application/state/terminalSettingsStore.ts');
  const { DEFAULT_KEY_BINDINGS } = await import('../../domain/models/keyBindings.ts');
  const { activeTabStore } = await import('../../application/state/activeTabStore.ts');
  const previousActiveTab = activeTabStore.getActiveTabId();
  const previousSettings = getTerminalSettingsSnapshot();

  const rootNode = window.document.getElementById('root');
  assert.ok(rootNode);
  const root = createRoot(rootNode);

  const workspace: Workspace = {
    id: 'ws-context-test',
    title: 'Prod Split',
    focusedSessionId: 's-1',
    root: { id: 'p-1', type: 'pane', sessionId: 's-1' },
  };
  const requested: string[] = [];
  const noop = () => {};

  const Harness: React.FC<{ onRequestAddToWorkspace?: (workspaceId: string) => void }> = ({
    onRequestAddToWorkspace,
  }) => {
    const { t } = useI18n();
    return (
      <WorkspaceTopTab
        workspace={workspace}
        tabDoubleClickBehavior="copy"
        paneCount={1}
        workspaceSessionIds={['s-1']}
        workspaceSessions={[]}
        isBeingDragged={false}
        isDraggingForReorder={false}
        shiftStyle={{}}
        showDropIndicatorBefore={false}
        showDropIndicatorAfter={false}
        isHostDropTarget={false}
        onTabDragStart={noop}
        onTabDragEnd={noop}
        onTabDragOver={noop}
        onTabDragLeave={noop}
        onTabDrop={noop}
        onRenameWorkspace={noop}
        onCopyWorkspace={noop}
        onRequestAddToWorkspace={onRequestAddToWorkspace}
        onCloseWorkspace={noop}
        renderBulkCloseItems={() => null}
        t={t}
      />
    );
  };

  const openTabMenu = async () => {
    const tab = window.document.querySelector<HTMLElement>('[data-tab-id="ws-context-test"]');
    assert.ok(tab, 'workspace tab should render');
    await act(async () => {
      tab.dispatchEvent(new window.MouseEvent('contextmenu', {
        bubbles: true,
        button: 2,
        clientX: 20,
        clientY: 20,
      }));
    });
  };

  try {
    await act(async () => {
      root.render(
        <I18nProvider locale="en">
          <Harness onRequestAddToWorkspace={(id) => requested.push(id)} />
        </I18nProvider>,
      );
    });

    publishTerminalSettingsSnapshot({ ...previousSettings, hotkeyScheme: 'mac', keyBindings: DEFAULT_KEY_BINDINGS });
    await openTabMenu();
    const addMenuItem = Array.from(window.document.querySelectorAll('[role="menuitem"]'))
      .find((item): item is HTMLElement => (item as Element).textContent?.includes('Add Session to Workspace') ?? false);
    assert.ok(addMenuItem, 'Add Session to Workspace menu item should render');
    assert.equal(addMenuItem.querySelector('span'), null, 'inactive workspace');
    await act(async () => {
      activeTabStore.setActiveTabId(workspace.id);
      await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
    });
    assert.equal(addMenuItem.querySelector('span')?.textContent, '⌘N');
    await act(async () => publishTerminalSettingsSnapshot({
      ...previousSettings, hotkeyScheme: 'pc', keyBindings: DEFAULT_KEY_BINDINGS,
    }));
    assert.equal(addMenuItem.querySelector('span')?.textContent, 'Ctrl+N');
    await act(async () => publishTerminalSettingsSnapshot({ ...previousSettings, hotkeyScheme: 'disabled' }));
    assert.equal(addMenuItem.querySelector('span'), null);

    await act(async () => {
      addMenuItem.click();
    });
    assert.deepEqual(requested, ['ws-context-test']);

    await act(async () => {
      root.render(
        <I18nProvider locale="en">
          <Harness />
        </I18nProvider>,
      );
    });

    await openTabMenu();
    const absentItem = Array.from(window.document.querySelectorAll('[role="menuitem"]'))
      .find((item) => (item as Element).textContent?.includes('Add Session to Workspace'));
    assert.equal(absentItem, undefined, 'menu item should be omitted when callback is absent');

    const topTabsSource = readFileSync(new URL('../TopTabs.tsx', import.meta.url), 'utf8');
    assert.match(topTabsSource, /<WorkspaceTopTab\b[\s\S]*?onRequestAddToWorkspace=\{onRequestAddToWorkspace\}/);
    const baseProps = {
      onRequestAddToWorkspace: noop,
    } as unknown as Parameters<typeof topTabsAreEqual>[0];
    const nextProps = {
      onRequestAddToWorkspace: () => {},
    } as unknown as Parameters<typeof topTabsAreEqual>[1];
    assert.equal(topTabsAreEqual(baseProps, baseProps), true);
    assert.equal(topTabsAreEqual(baseProps, nextProps), false);
  } finally {
    await act(async () => {
      root.unmount();
      await new Promise((resolve) => setTimeout(resolve, 25));
    });
    activeTabStore.setActiveTabId(previousActiveTab);
    publishTerminalSettingsSnapshot(previousSettings);
    dom.window.close();
    for (const [key, descriptor] of previousGlobals) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else delete (globalThis as Record<string, unknown>)[key];
    }
  }
});
