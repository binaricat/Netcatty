import assert from 'node:assert/strict';
import test from 'node:test';
import React from 'react';
import { I18nProvider } from '../application/i18n/I18nProvider';
import { createDomRenderer, dispatchDomEvent, flushEffects, installDomEnvironment } from './test-support/renderReactDom';

test('sync welcome defers backup access and clears the master key form on cancel', async () => {
  const dom = installDomEnvironment();
  const globals = ['localStorage', 'MutationObserver', 'NodeFilter', 'HTMLInputElement'] as const;
  const previous = globals.map(key => Object.getOwnPropertyDescriptor(globalThis, key));
  for (const key of globals) Object.defineProperty(globalThis, key, { configurable: true, value: dom.window[key] });
  let lists = 0;
  Object.defineProperty(dom.window, 'netcatty', { configurable: true, value: {
    getVaultBackupCapabilities: async () => ({ encryptionAvailable: true }),
    listVaultBackups: async () => { lists++; return []; },
  } });
  const renderer = await createDomRenderer(dom.document);
  const click = async (text: string) => {
    const node = [...dom.document.querySelectorAll('button')].find(el => el.textContent === text);
    assert.ok(node, text);
    await dispatchDomEvent(node, new dom.window.MouseEvent('click', { bubbles: true }));
    await flushEffects();
  };
  try {
    const { GatekeeperScreen } = await import('./cloud-sync/CloudSyncControls');
    const { LocalBackupsPanel } = await import('./cloud-sync/CloudSyncLocalBackupsPanel');
    await renderer.render(
      <I18nProvider locale="en">
        <GatekeeperScreen>
          <LocalBackupsPanel restoreDisabledReason="no-master-key" onApplyPayload={() => assert.fail()} />
        </GatekeeperScreen>
      </I18nProvider>,
    );
    assert.equal(lists, 0);
    assert.equal(dom.document.querySelector('input'), null);
    await click('Local Backup History');
    assert.equal(lists, 1);
    assert.match(dom.document.body.textContent ?? '', /No local backups yet/);
    assert.doesNotMatch(dom.document.body.textContent ?? '', /Clear all backups|Master key required|This folder alone/);
    await click('Local Backup History');
    await click('Set up master key');
    const input = dom.document.querySelector('input[type=password]');
    assert.ok(input);
    const setValue = Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'value')!.set!;
    setValue.call(input, 'temporary-test-value');
    await dispatchDomEvent(input, new dom.window.Event('input', { bubbles: true }));
    await click('Cancel');
    assert.equal(dom.document.querySelector('form'), null);
    await click('Set up master key');
    const fields = dom.document.querySelectorAll<HTMLInputElement>('input[type=password]');
    assert.equal(fields.length, 2);
    assert.equal(fields[0].value, '');
    assert.equal(dom.document.querySelector<HTMLButtonElement>('button[type=submit]')?.disabled, true);
  } finally {
    await renderer.unmount();
    globals.forEach((key, i) => {
      const descriptor = previous[i];
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    });
    dom.cleanup();
  }
});
