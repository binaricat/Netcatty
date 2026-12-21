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
  const saved: number[] = [];
  Object.defineProperty(dom.window, 'netcatty', { configurable: true, value: {
    getVaultBackupCapabilities: async () => ({ encryptionAvailable: true }),
    listVaultBackups: async () => ++lists === 1 ? [] : [{
      id: 'fixture', createdAt: 1, reason: 'before_restore', fingerprint: 'fixture',
      preview: { hostCount: 1, keyCount: 0, snippetCount: 0, noteCount: 0, identityCount: 0, portForwardingRuleCount: 0 },
    }],
    trimVaultBackups: async ({ maxCount }: { maxCount: number }) => { saved.push(maxCount); },
    clearVaultBackups: async () => assert.fail('cancel must keep backups'),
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
          <LocalBackupsPanel inDialog restoreDisabledReason="no-master-key" onApplyPayload={() => assert.fail()} />
        </GatekeeperScreen>
      </I18nProvider>,
    );
    assert.equal(lists, 0);
    assert.equal(dom.document.querySelector('input'), null);
    await click('Local Backup History');
    assert.equal(lists, 1);
    const dialog = dom.document.querySelector('[role="dialog"]');
    assert.ok(dialog);
    assert.equal(dialog.querySelector('input[type=number]'), null);
    assert.equal(dialog.textContent?.match(/Local Backup History/g)?.length, 1);
    assert.match(dom.document.body.textContent ?? '', /No local backups yet/);
    assert.doesNotMatch(dom.document.body.textContent ?? '', /Clear all backups|Master key required|This folder alone/);
    await dispatchDomEvent(dialog, new dom.window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    await flushEffects();
    assert.equal(dom.document.querySelector('[role="dialog"]'), null);
    assert.equal(dom.document.querySelector('input[type=number]'), null);
    await click('Local Backup History');
    const history = dom.document.querySelector('[role="dialog"]');
    assert.ok(history);
    assert.match(history.textContent ?? '', /Master key required/);
    assert.equal([...history.querySelectorAll('button')].some(button => button.textContent === 'Restore'), false);
    await click('Backup Retention');
    assert.equal(dom.document.querySelector('[role="dialog"] li'), null);
    const number = () => dom.document.querySelector<HTMLInputElement>('input[type=number]')!;
    const setValue = Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'value')!.set!;
    assert.equal(number().value, '20');
    setValue.call(number(), '12');
    await dispatchDomEvent(number(), new dom.window.Event('input', { bubbles: true }));
    await click('Cancel');
    assert.deepEqual(saved, []);
    assert.ok(dom.document.querySelector('[role="dialog"] li'));
    await click('Backup Retention');
    assert.equal(number().value, '20');
    setValue.call(number(), '13');
    await dispatchDomEvent(number(), new dom.window.Event('input', { bubbles: true }));
    await click('Save');
    assert.deepEqual(saved, [13]);
    assert.equal(number(), null);
    await click('Backup Retention');
    assert.equal(number().value, '13');
    await dispatchDomEvent(number(), new dom.window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    await flushEffects();
    assert.equal(number(), null);
    await click('Backup Retention');
    const closeEditor = dom.document.querySelector('button[data-dialog-close]:not([aria-hidden])');
    assert.ok(closeEditor);
    await dispatchDomEvent(closeEditor, new dom.window.MouseEvent('click', { bubbles: true }));
    await flushEffects();
    assert.deepEqual(saved, [13]);
    const restoredHistory = dom.document.querySelector('[role="dialog"]');
    assert.ok(restoredHistory?.querySelector('li'));
    await click('Clear all backups');
    const dialogs = dom.document.querySelectorAll('[role="dialog"]');
    assert.equal(dialogs.length, 2);
    await dispatchDomEvent(dialogs[1], new dom.window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    await flushEffects();
    assert.equal(dom.document.querySelectorAll('[role="dialog"]').length, 1);
    assert.equal(dom.document.querySelector('[role="dialog"]'), restoredHistory);
    const close = dom.document.querySelector('button[data-dialog-close]:not([aria-hidden])');
    assert.ok(close);
    await dispatchDomEvent(close, new dom.window.MouseEvent('click', { bubbles: true }));
    await flushEffects();
    assert.equal(dom.document.querySelector('[role="dialog"]'), null);
    await click('Set up master key');
    const input = dom.document.querySelector('input[type=password]');
    assert.ok(input);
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
