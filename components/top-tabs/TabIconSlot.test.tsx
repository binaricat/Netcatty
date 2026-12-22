import assert from 'node:assert/strict';
import test from 'node:test';
import React from 'react';
import { useTrackShortcutModifierHeld } from '../../application/state/useShortcutModifierHeld';
import { createDomRenderer, dispatchDomEvent, installDomEnvironment } from '../test-support/renderReactDom';

test('the original tab icon stays mounted while its shortcut number is shown', async () => {
  const dom = installDomEnvironment();
  const renderer = await createDomRenderer(dom.document);
  try {
    const { TabIconSlot } = await import('./TopTabItems');
    function Tab() {
      useTrackShortcutModifierHeld('⌘ + [1...9]', 'mac');
      return <TabIconSlot shortcutNumber={3}><img alt="Shell" width={16} height={16} /></TabIconSlot>;
    }

    await renderer.render(<Tab />);
    const icon = renderer.container.querySelector('img');
    assert.ok(icon);
    await dispatchDomEvent(dom.window, new dom.window.KeyboardEvent('keydown', { key: 'Meta', metaKey: true }));
    assert.equal(renderer.container.textContent, '3');
    assert.equal(renderer.container.querySelector('img'), icon);

    await dispatchDomEvent(dom.window, new dom.window.KeyboardEvent('keyup', { key: 'Meta' }));
    assert.equal(renderer.container.textContent, '');
    assert.equal(renderer.container.querySelector('img'), icon);
  } finally {
    await renderer.unmount();
    dom.cleanup();
  }
});
