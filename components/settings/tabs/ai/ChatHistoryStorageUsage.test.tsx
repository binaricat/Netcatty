import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import React, { act } from 'react';
import { createRoot } from 'react-dom/client';
import type { AISession } from '../../../../infrastructure/ai/types';
import { STORAGE_KEY_AI_SESSIONS_IDB_RECOVERY } from '../../../../infrastructure/config/storageKeys';
import {
  idbPutSessions,
  openAiSessionsIdb,
  resetAiSessionsIdbForTests,
} from '../../../../application/state/aiSessionIdbStorage';
import { installFakeIndexedDb } from '../../../../application/state/testSupport/fakeIndexedDb';
import { I18nProvider } from '../../../../application/i18n/I18nProvider';
import { ChatHistoryStorageUsage } from './ChatHistoryStorageUsage';

function makeSession(id: string, updatedAt: number): AISession {
  return {
    id,
    title: id,
    agentId: 'catty',
    scope: { type: 'global' },
    messages: [],
    createdAt: updatedAt,
    updatedAt,
  };
}

test('ChatHistoryStorageUsage surfaces quarantined records immediately and deletes them by key without reading them', async () => {
  const dom = new JSDOM('<div id="root"></div>', { url: 'https://example.test' });
  const keys = ['window', 'document', 'localStorage', 'CustomEvent', 'Event', 'IS_REACT_ACT_ENVIRONMENT'] as const;
  const previous = keys.map((key) => Object.getOwnPropertyDescriptor(globalThis, key));
  const values = [dom.window, dom.window.document, dom.window.localStorage, dom.window.CustomEvent, dom.window.Event, true];
  for (const [index, key] of keys.entries()) {
    Object.defineProperty(globalThis, key, { value: values[index], configurable: true, writable: true });
  }

  const readKeys: string[] = [];
  const idb = installFakeIndexedDb({
    onGet: (storeName, key) => {
      if (storeName === 'sessions') readKeys.push(key);
    },
  });

  const container = dom.window.document.getElementById('root')!;
  const root = createRoot(container);

  try {
    const db = await openAiSessionsIdb();
    await idbPutSessions(db, [makeSession('healthy-chat', 2), makeSession('huge-chat', 1)]);
    dom.window.localStorage.setItem(
      STORAGE_KEY_AI_SESSIONS_IDB_RECOVERY,
      JSON.stringify({ pendingReadId: null, quarantinedIds: ['huge-chat'] }),
    );

    await act(async () => {
      root.render(
        <I18nProvider locale="en">
          <ChatHistoryStorageUsage />
        </I18nProvider>,
      );
    });

    // Quarantined notice and Remove button appear immediately, before clicking Measure
    const statusBefore = container.querySelector('[role="status"]')?.textContent ?? '';
    assert.match(statusBefore, /Oversized or unreadable records skipped to prevent crashes · 1\./);
    const buttonsBefore = Array.from(container.querySelectorAll('button'));
    assert.equal(buttonsBefore.length, 2);
    assert.equal(buttonsBefore[0].textContent, 'Remove oversized records');
    assert.equal(buttonsBefore[1].textContent, 'Measure');

    // Measure skips the quarantined key and reports 2 total records, 1 excluded
    await act(async () => {
      buttonsBefore[1].click();
    });
    assert.deepEqual(readKeys, ['healthy-chat']);
    const statusAfterMeasure = container.querySelector('[role="status"]')?.textContent ?? '';
    assert.match(statusAfterMeasure, /Saved records · 2\./);
    assert.match(statusAfterMeasure, /Records excluded from the size estimate · 1\./);

    // Clicking Remove deletes 'huge-chat' by key without ever reading it, clears quarantine, and refreshes usage
    readKeys.length = 0;
    await act(async () => {
      buttonsBefore[0].click();
    });

    assert.deepEqual(readKeys, ['healthy-chat']);
    assert.deepEqual(
      idb.db.dumpStore('sessions').map((record) => (record as AISession).id),
      ['healthy-chat'],
    );
    assert.equal(dom.window.localStorage.getItem(STORAGE_KEY_AI_SESSIONS_IDB_RECOVERY), null);

    const buttonsAfterRemove = Array.from(container.querySelectorAll('button'));
    assert.equal(buttonsAfterRemove.length, 1);
    assert.equal(buttonsAfterRemove[0].textContent, 'Measure');

    const statusAfterRemove = container.querySelector('[role="status"]')?.textContent ?? '';
    assert.match(statusAfterRemove, /Saved records · 1\./);
    assert.doesNotMatch(statusAfterRemove, /Records excluded/);
    assert.match(statusAfterRemove, /Removed oversized or unreadable records · 1\./);
  } finally {
    await act(async () => {
      root.unmount();
    });
    idb.restore();
    resetAiSessionsIdbForTests();
    for (const [index, key] of keys.entries()) {
      const descriptor = previous[index];
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    }
    dom.window.close();
  }
});
