import assert from 'node:assert/strict';
import test from 'node:test';

import en from '../application/i18n/locales/en.ts';
import es from '../application/i18n/locales/es.ts';
import ru from '../application/i18n/locales/ru.ts';
import zhCN from '../application/i18n/locales/zh-CN.ts';
import zhTW from '../application/i18n/locales/zh-TW.ts';
import {
  getAppLevelActions,
  getTerminalPassthroughActions,
} from '../application/state/useGlobalHotkeys.ts';
import { findActiveSystemShortcutConflict } from './activeKeyBindings.ts';
import { resolveKeyBindings } from './customKeyBindings.ts';
import { DEFAULT_KEY_BINDINGS, matchesKeyBinding } from './models/keyBindings.ts';

test('add-session-to-workspace defaults to Cmd+N on macOS and Ctrl+N on PC without conflicts', () => {
  const binding = DEFAULT_KEY_BINDINGS.find((entry) => entry.id === 'add-session-to-workspace');
  assert.ok(binding, 'add-session-to-workspace must exist in DEFAULT_KEY_BINDINGS');
  assert.equal(binding.action, 'addSessionToWorkspace');
  assert.equal(binding.label, 'Add Session to Workspace');
  assert.equal(binding.category, 'app');
  assert.equal(binding.mac, '⌘ + N');
  assert.equal(binding.pc, 'Ctrl + N');

  assert.deepEqual(
    DEFAULT_KEY_BINDINGS.filter((entry) => entry.mac === binding.mac).map((entry) => entry.id),
    ['add-session-to-workspace'],
  );
  assert.deepEqual(
    DEFAULT_KEY_BINDINGS.filter((entry) => entry.pc === binding.pc).map((entry) => entry.id),
    ['add-session-to-workspace'],
  );

  assert.equal(
    findActiveSystemShortcutConflict('⌘ + N', 'mac', DEFAULT_KEY_BINDINGS)?.id,
    'add-session-to-workspace',
  );
  assert.equal(
    findActiveSystemShortcutConflict('Ctrl + N', 'pc', DEFAULT_KEY_BINDINGS)?.id,
    'add-session-to-workspace',
  );

  // Conditional shortcuts stay out of both fixed terminal passthrough and
  // unconditional app-level short-circuit sets so unconsumed events keep full
  // terminal handling (legacy, Kitty, Win32, broadcast).
  assert.equal(getTerminalPassthroughActions().has('addSessionToWorkspace'), false);
  assert.equal(getAppLevelActions().has('addSessionToWorkspace'), false);

  assert.equal(
    matchesKeyBinding(
      { key: 'n', code: 'KeyN', metaKey: true, ctrlKey: false, altKey: false, shiftKey: false } as KeyboardEvent,
      binding.mac,
      true,
    ),
    true,
  );
  assert.equal(
    matchesKeyBinding(
      { key: 'n', code: 'KeyN', metaKey: false, ctrlKey: true, altKey: false, shiftKey: false } as KeyboardEvent,
      binding.pc,
      false,
    ),
    true,
  );
  assert.equal(
    matchesKeyBinding(
      { key: 'N', code: 'KeyN', metaKey: false, ctrlKey: true, altKey: false, shiftKey: true } as KeyboardEvent,
      binding.pc,
      false,
    ),
    false,
  );
  assert.equal(
    matchesKeyBinding(
      { key: 'n', code: 'KeyN', metaKey: false, ctrlKey: true, altKey: false, shiftKey: false } as KeyboardEvent,
      binding.mac,
      true,
    ),
    false,
  );
});

test('custom app shortcuts evict add-session-to-workspace defaults per scheme while SFTP overrides leave it intact', () => {
  const pcOverride = resolveKeyBindings(DEFAULT_KEY_BINDINGS, {
    'open-hosts': { pc: 'Ctrl + N' },
  });
  assert.equal(pcOverride.find((entry) => entry.id === 'add-session-to-workspace')?.pc, 'Disabled');
  assert.equal(pcOverride.find((entry) => entry.id === 'add-session-to-workspace')?.mac, '⌘ + N');

  const sftpOverride = resolveKeyBindings(DEFAULT_KEY_BINDINGS, {
    'sftp-new-folder': { pc: 'Ctrl + N', mac: '⌘ + N' },
  });
  assert.equal(sftpOverride.find((entry) => entry.id === 'add-session-to-workspace')?.pc, 'Ctrl + N');
  assert.equal(sftpOverride.find((entry) => entry.id === 'add-session-to-workspace')?.mac, '⌘ + N');
});

test('add-session-to-workspace shortcut and workspace tab menu labels are localized across all locales', () => {
  const locales = [
    ['en', en],
    ['es', es],
    ['ru', ru],
    ['zh-CN', zhCN],
    ['zh-TW', zhTW],
  ] as const;

  for (const [name, messages] of locales) {
    assert.ok(messages['settings.shortcuts.binding.add-session-to-workspace']?.trim(), `${name} shortcut label`);
    assert.ok(messages['tabs.addSessionToWorkspace']?.trim(), `${name} tab menu label`);
    if (name !== 'en') {
      assert.notEqual(
        messages['settings.shortcuts.binding.add-session-to-workspace'],
        en['settings.shortcuts.binding.add-session-to-workspace'],
        `${name} shortcut label should be localized`,
      );
      assert.notEqual(
        messages['tabs.addSessionToWorkspace'],
        en['tabs.addSessionToWorkspace'],
        `${name} tab menu label should be localized`,
      );
    }
  }
});
