import assert from 'node:assert/strict';
import test, { type TestContext } from 'node:test';
import { STORAGE_KEY_TERM_BACKGROUND_IMAGE } from '../../infrastructure/config/storageKeys';
import { TerminalBackgroundImageStore } from './terminalBackgroundImageStore';

const ONE_PIXEL_PNG =
  'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAFgwJ/lK3Q6wAAAABJRU5ErkJggg==';

type StorageLike = {
  getItem: (key: string) => string | null;
  setItem: (key: string, value: string) => void;
  removeItem: (key: string) => void;
};

function installGlobals(t: TestContext, bridge: unknown, localStorageImpl: StorageLike): void {
  const previousLocalStorage = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  const previousWindow = Object.getOwnPropertyDescriptor(globalThis, 'window');
  Object.defineProperty(globalThis, 'localStorage', {
    value: localStorageImpl,
    configurable: true,
    writable: true,
  });
  Object.defineProperty(globalThis, 'window', {
    value: { netcatty: bridge },
    configurable: true,
    writable: true,
  });
  t.after(() => {
    if (previousLocalStorage) {
      Object.defineProperty(globalThis, 'localStorage', previousLocalStorage);
    } else {
      delete (globalThis as { localStorage?: unknown }).localStorage;
    }
    if (previousWindow) {
      Object.defineProperty(globalThis, 'window', previousWindow);
    } else {
      delete (globalThis as { window?: unknown }).window;
    }
  });
}

test('selectImage rolls back the saved file when metadata persistence fails', async (t) => {
  const savedKeys = new Map<string, string>();
  const cleared: string[] = [];
  const persisted: Array<Record<string, unknown>> = [];
  installGlobals(t, {
    terminalBackgroundSelectImage: async () => ({ dataUrl: ONE_PIXEL_PNG }),
    terminalBackgroundSaveImage: async (payload: { previousFileName?: string | null }) => {
      persisted.push(payload);
      return { fileName: 'background-new.png' };
    },
    terminalBackgroundClearImage: async (fileName: string) => {
      cleared.push(fileName);
      return { success: true };
    },
  }, {
    getItem: (key) => savedKeys.get(key) ?? null,
    setItem: () => {
      throw new DOMException('quota', 'QuotaExceededError');
    },
    removeItem: (key) => {
      savedKeys.delete(key);
    },
  });

  const store = new TerminalBackgroundImageStore();
  const result = await store.selectImage();

  assert.deepEqual(result, { ok: false, error: 'save_failed' });
  assert.equal(store.getSnapshot().fileName, null);
  assert.equal(store.getSnapshot().enabled, false);
  assert.equal(store.getSnapshot().dataUrl, null);
  assert.equal(store.getSnapshot().error, 'save_failed');
  assert.deepEqual(persisted, [{ dataUrl: ONE_PIXEL_PNG, previousFileName: null }]);
  assert.deepEqual(cleared, ['background-new.png']);
  assert.equal(savedKeys.size, 0);
});

test('selectImage clears the previous file only after metadata persists', async (t) => {
  const storage = new Map<string, string>([
    [STORAGE_KEY_TERM_BACKGROUND_IMAGE, JSON.stringify({
      enabled: true,
      fileName: 'background-old.png',
      opacity: 0.2,
      blurPx: 4,
      fitMode: 'cover',
    })],
  ]);
  const cleared: string[] = [];
  installGlobals(t, {
    terminalBackgroundSelectImage: async () => ({ dataUrl: ONE_PIXEL_PNG }),
    terminalBackgroundSaveImage: async () => ({ fileName: 'background-new.png' }),
    terminalBackgroundClearImage: async (fileName: string) => {
      cleared.push(fileName);
      return { success: true };
    },
  }, {
    getItem: (key) => storage.get(key) ?? null,
    setItem: (key, value) => {
      storage.set(key, value);
    },
    removeItem: (key) => {
      storage.delete(key);
    },
  });

  const store = new TerminalBackgroundImageStore();
  const result = await store.selectImage();

  assert.deepEqual(result, { ok: true });
  assert.equal(store.getSnapshot().fileName, 'background-new.png');
  assert.equal(store.getSnapshot().dataUrl, ONE_PIXEL_PNG);
  assert.equal(store.getSnapshot().status, 'ready');
  assert.deepEqual(cleared, ['background-old.png']);
  assert.equal(
    JSON.parse(storage.get(STORAGE_KEY_TERM_BACKGROUND_IMAGE) ?? '{}').fileName,
    'background-new.png',
  );
});

test('setApplyTo persists the selected target and notifies listeners', async (t) => {
  const storage = new Map<string, string>();
  installGlobals(t, {}, {
    getItem: (key) => storage.get(key) ?? null,
    setItem: (key, value) => {
      storage.set(key, value);
    },
    removeItem: (key) => {
      storage.delete(key);
    },
  });

  const store = new TerminalBackgroundImageStore();
  let notifications = 0;
  const unsubscribe = store.subscribe(() => {
    notifications += 1;
  });
  t.after(unsubscribe);

  store.setApplyTo('vaults');
  assert.equal(store.getSnapshot().applyTo, 'vaults');
  assert.equal(notifications, 1);
  assert.equal(
    JSON.parse(storage.get(STORAGE_KEY_TERM_BACKGROUND_IMAGE) ?? '{}').applyTo,
    'vaults',
  );

  store.setApplyTo('vaults');
  assert.equal(notifications, 1);

  store.setApplyTo('both');
  assert.equal(
    JSON.parse(storage.get(STORAGE_KEY_TERM_BACKGROUND_IMAGE) ?? '{}').applyTo,
    'both',
  );
});

test('stored applyTo loads on startup and defaults to terminal', (t) => {
  const storage = new Map<string, string>([
    [STORAGE_KEY_TERM_BACKGROUND_IMAGE, JSON.stringify({
      enabled: true,
      fileName: 'background-old.png',
      applyTo: 'vaults',
    })],
  ]);
  installGlobals(t, {}, {
    getItem: (key) => storage.get(key) ?? null,
    setItem: (key, value) => {
      storage.set(key, value);
    },
    removeItem: (key) => {
      storage.delete(key);
    },
  });
  assert.equal(new TerminalBackgroundImageStore().getSnapshot().applyTo, 'vaults');

  storage.set(STORAGE_KEY_TERM_BACKGROUND_IMAGE, JSON.stringify({
    enabled: true,
    fileName: 'background-old.png',
  }));
  assert.equal(new TerminalBackgroundImageStore().getSnapshot().applyTo, 'terminal');
});
