import assert from 'node:assert/strict';
import test from 'node:test';
import {
  reduceRemoteDesktopKeyboardGrabChanged,
  canGrabRemoteDesktopKeyboard,
} from './remoteDesktopKeyboardGrab.ts';

test('reduceRemoteDesktopKeyboardGrabChanged suspends active remote grab only on blur and clears on hard resets', () => {
  assert.equal(
    reduceRemoteDesktopKeyboardGrabChanged('remote', { active: false, reason: 'blur' }),
    'suspended',
  );
  assert.equal(
    reduceRemoteDesktopKeyboardGrabChanged('suspended', { active: false, reason: 'blur' }),
    'suspended',
  );
  assert.equal(
    reduceRemoteDesktopKeyboardGrabChanged('local', { active: false, reason: 'blur' }),
    'local',
  );

  for (const reason of ['hide', 'minimize', 'navigation', 'render-process-gone', 'explicit', undefined] as const) {
    assert.equal(
      reduceRemoteDesktopKeyboardGrabChanged('remote', { active: false, reason }),
      'local',
      `remote must reset to local on reason=${String(reason)}`,
    );
    assert.equal(
      reduceRemoteDesktopKeyboardGrabChanged('suspended', { active: false, reason }),
      'local',
      `suspended must reset to local on reason=${String(reason)}`,
    );
  }

  assert.equal(reduceRemoteDesktopKeyboardGrabChanged('local', { active: true }), 'local');
  assert.equal(reduceRemoteDesktopKeyboardGrabChanged('suspended', null), 'suspended');
});

test('Only visible focused connected writable panes may grab the keyboard', () => {
  const interactive = { isVisible: true, isFocused: true, status: 'connected', viewOnly: false } as const;
  assert.equal(canGrabRemoteDesktopKeyboard(interactive), true);
  for (const overrides of [
    { isVisible: false },
    { isFocused: false },
    { status: 'connecting' },
    { status: 'disconnected' },
    { viewOnly: true },
  ] as const) {
    assert.equal(canGrabRemoteDesktopKeyboard({ ...interactive, ...overrides }), false);
  }
});
