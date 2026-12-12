import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import React, { act } from 'react';
import { createRoot } from 'react-dom/client';
import { readTitleNamingPreference, saveTitleNamingPreference } from '../../../../application/state/titleNamingPreference';
import { TitleNamingPreference } from './TitleNamingPreference';
import { DEFAULT_HISTORY_TITLE_NAMING_PROMPT } from '../../../../domain/aiSessionTitle';

test('a saved preference loads and the reset button restores the default', async () => {
  const dom = new JSDOM('<div id="root"></div>', { url: 'https://example.test' });
  const keys = ['window', 'document', 'localStorage', 'IS_REACT_ACT_ENVIRONMENT'] as const;
  const previous = keys.map((key) => Object.getOwnPropertyDescriptor(globalThis, key));
  const values = [dom.window, dom.window.document, dom.window.localStorage, true];
  for (const [index, key] of keys.entries()) {
    Object.defineProperty(globalThis, key, { value: values[index], configurable: true, writable: true });
  }
  const container = dom.window.document.getElementById('root')!;
  const root = createRoot(container);
  try {
    assert.equal(saveTitleNamingPreference('Project first'), true);
    await act(async () => root.render(<TitleNamingPreference />));
    const textarea = container.querySelector('textarea')!;
    assert.equal(textarea.value, 'Project first');
    assert.equal(textarea.maxLength, 480);
    const [save, reset] = container.querySelectorAll('button');
    assert.equal(save.disabled, true);
    assert.equal(reset.disabled, false);
    await act(async () => reset.click());
    assert.equal(textarea.value, DEFAULT_HISTORY_TITLE_NAMING_PROMPT);
    assert.equal(readTitleNamingPreference(), '');
    assert.equal(reset.disabled, true);
    assert.ok(container.querySelector('[role="status"]'));
  } finally {
    await act(async () => root.unmount());
    for (const [index, key] of keys.entries()) {
      const descriptor = previous[index];
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    }
    dom.window.close();
  }
});
