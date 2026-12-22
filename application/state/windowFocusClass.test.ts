import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { JSDOM } from 'jsdom';

import {
  installWindowFocusClass,
  WINDOW_UNFOCUSED_CLASS,
} from './windowFocusClass';

test('installWindowFocusClass tracks focus, blur, visibility, and cleans up on dispose', () => {
  const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost' });
  const { window, document } = dom.window;

  let hasFocus = true;
  let visibilityState: DocumentVisibilityState = 'visible';
  Object.defineProperty(document, 'hasFocus', {
    configurable: true,
    value: () => hasFocus,
  });
  Object.defineProperty(document, 'visibilityState', {
    configurable: true,
    get: () => visibilityState,
  });

  const dispose = installWindowFocusClass(window, document);
  try {
    assert.equal(document.documentElement.classList.contains(WINDOW_UNFOCUSED_CLASS), false);

    hasFocus = false;
    window.dispatchEvent(new window.Event('blur'));
    assert.equal(document.documentElement.classList.contains(WINDOW_UNFOCUSED_CLASS), true);

    hasFocus = true;
    window.dispatchEvent(new window.Event('focus'));
    assert.equal(document.documentElement.classList.contains(WINDOW_UNFOCUSED_CLASS), false);

    visibilityState = 'hidden';
    document.dispatchEvent(new window.Event('visibilitychange'));
    assert.equal(document.documentElement.classList.contains(WINDOW_UNFOCUSED_CLASS), true);

    visibilityState = 'visible';
    hasFocus = true;
    document.dispatchEvent(new window.Event('visibilitychange'));
    assert.equal(document.documentElement.classList.contains(WINDOW_UNFOCUSED_CLASS), false);

    dispose();
    assert.equal(document.documentElement.classList.contains(WINDOW_UNFOCUSED_CLASS), false);

    hasFocus = false;
    window.dispatchEvent(new window.Event('blur'));
    assert.equal(document.documentElement.classList.contains(WINDOW_UNFOCUSED_CLASS), false);
  } finally {
    window.close();
  }
});

test('installWindowFocusClass initializes unfocused when document starts without focus', () => {
  const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost' });
  const { window, document } = dom.window;
  Object.defineProperty(document, 'hasFocus', {
    configurable: true,
    value: () => false,
  });

  const dispose = installWindowFocusClass(window, document);
  try {
    assert.equal(document.documentElement.classList.contains(WINDOW_UNFOCUSED_CLASS), true);
  } finally {
    dispose();
    window.close();
  }
});

test('index.css pauses infinite ambient animations on blur and gates toolbar backdrop blur', () => {
  const css = readFileSync(new URL('../../index.css', import.meta.url), 'utf8');
  assert.match(
    css,
    /html\.netcatty-window-unfocused\s+\.session-activity-dot[\s\S]*?html\.netcatty-window-unfocused\s+\.coding-cli-icon-busy[\s\S]*?html\.netcatty-window-unfocused\s+\.coding-cli-icon-waiting[\s\S]*?animation-play-state:\s*paused\s*!important/,
  );
  assert.match(
    css,
    /html\.netcatty-window-unfocused\s+\.xterm-cursor-blink[\s\S]*?animation-play-state:\s*paused\s*!important/,
  );
  assert.match(
    css,
    /html\.window-background-blur:not\(\.netcatty-window-unfocused\)\s+\.terminal-toolbar-surface\s*\{[\s\S]*?backdrop-filter:\s*blur\(12px\)/,
  );
});
