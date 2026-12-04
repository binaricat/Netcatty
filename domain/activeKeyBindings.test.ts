import assert from 'node:assert/strict';
import test from 'node:test';

import {
  findActiveSystemShortcutConflict,
  getMenuShortcut,
  listActiveSystemBindings,
} from './activeKeyBindings.ts';
import { DEFAULT_KEY_BINDINGS, type KeyBinding } from './models/keyBindings.ts';

const withBindingOverride = (
  id: string,
  override: Partial<Pick<KeyBinding, 'mac' | 'pc'>>,
): KeyBinding[] => (
  DEFAULT_KEY_BINDINGS.map((binding) => (
    binding.id === id ? { ...binding, ...override } : binding
  ))
);

test('disabled scheme exposes no active system bindings', () => {
  assert.deepEqual(listActiveSystemBindings('disabled', DEFAULT_KEY_BINDINGS), []);
});

test('disabled scheme does not treat default tab or broadcast keys as occupied', () => {
  assert.equal(
    findActiveSystemShortcutConflict('Ctrl + 1', 'disabled', DEFAULT_KEY_BINDINGS),
    null,
  );
  assert.equal(
    findActiveSystemShortcutConflict('Ctrl + B', 'disabled', DEFAULT_KEY_BINDINGS),
    null,
  );
  assert.equal(
    findActiveSystemShortcutConflict('⌘ + 1', 'disabled', DEFAULT_KEY_BINDINGS),
    null,
  );
});

test('pc scheme reports the tab-switch binding for Ctrl+1', () => {
  const conflict = findActiveSystemShortcutConflict('Ctrl + 1', 'pc', DEFAULT_KEY_BINDINGS);

  assert.equal(conflict?.id, 'switch-tab-1-9');
});

test('pc scheme reports the broadcast binding for Ctrl+B', () => {
  const conflict = findActiveSystemShortcutConflict('Ctrl + B', 'pc', DEFAULT_KEY_BINDINGS);

  assert.equal(conflict?.id, 'broadcast');
});

test('mac scheme does not treat Ctrl+1 as a tab shortcut', () => {
  assert.equal(
    findActiveSystemShortcutConflict('Ctrl + 1', 'mac', DEFAULT_KEY_BINDINGS),
    null,
  );
});

test('mac scheme reports the tab-switch binding for Cmd+1', () => {
  const conflict = findActiveSystemShortcutConflict('⌘ + 1', 'mac', DEFAULT_KEY_BINDINGS);

  assert.equal(conflict?.id, 'switch-tab-1-9');
});

test('a Disabled individual binding is not a conflict', () => {
  const bindings = withBindingOverride('switch-tab-1-9', { pc: 'Disabled' });

  assert.equal(findActiveSystemShortcutConflict('Ctrl + 1', 'pc', bindings), null);
  assert.equal(findActiveSystemShortcutConflict('Ctrl + B', 'pc', bindings)?.id, 'broadcast');
});

test('menu hints follow the selected scheme and use compact platform chords', () => {
  assert.equal(getMenuShortcut('closeSession', 'mac', DEFAULT_KEY_BINDINGS), '⇧⌘W');
  assert.equal(getMenuShortcut('closeSession', 'pc', DEFAULT_KEY_BINDINGS), 'Ctrl+Shift+W');
  assert.equal(getMenuShortcut('sftpRename', 'mac', DEFAULT_KEY_BINDINGS), 'F2');
  assert.equal(getMenuShortcut('sftpRefresh', 'pc', DEFAULT_KEY_BINDINGS), 'F5');
  assert.equal(getMenuShortcut('sftpRefresh', 'disabled', DEFAULT_KEY_BINDINGS), undefined);
  assert.equal(getMenuShortcut('openHosts', 'mac', DEFAULT_KEY_BINDINGS), undefined);
  assert.equal(getMenuShortcut('closeTab', 'pc', []), undefined);
});

test('menu hints use an enabled secondary binding when the primary is unset', () => {
  const primary = DEFAULT_KEY_BINDINGS.find((binding) => binding.action === 'closeTab')!;
  const bindings = [
    { ...primary, mac: 'Disabled', pc: '' },
    { ...primary, id: 'extra-close-tab', extraOf: primary.id, mac: '⌘ + ⌥ + Z', pc: 'Ctrl + F4' },
  ];
  assert.equal(getMenuShortcut('closeTab', 'mac', bindings), '⌥⌘Z');
  assert.equal(getMenuShortcut('closeTab', 'pc', bindings), 'Ctrl+F4');
});
