import assert from 'node:assert/strict';
import test from 'node:test';
import { acquireFullscreenKeyboardLock } from './fullscreenKeyboardLock.ts';

test('Fall back to Escape and stop retrying after fullscreen exit', async () => {
  const scopes: (string[] | undefined)[] = [];
  const keyboard = {
    async lock(keys?: string[]) {
      scopes.push(keys);
      if (!keys) throw new Error('Full keyboard lock is unavailable');
    },
  };
  const release = acquireFullscreenKeyboardLock(keyboard, 'all');
  await Promise.resolve();
  assert.deepEqual(scopes, [undefined, ['Escape']]);
  release();
  acquireFullscreenKeyboardLock(keyboard, 'all')();
  await Promise.resolve();
  assert.deepEqual(scopes, [undefined, ['Escape'], undefined]);
});

test('acquireFullscreenKeyboardLock locks Escape and unlocks cleanly on release', async () => {
  const lockedKeys: string[][] = [];
  let unlockCalls = 0;
  const release = acquireFullscreenKeyboardLock({
    lock: async (keys) => {
      lockedKeys.push(keys ?? []);
    },
    unlock: () => {
      unlockCalls += 1;
    },
  });

  assert.deepEqual(lockedKeys, [['Escape']]);
  assert.equal(unlockCalls, 0);

  release();
  release();
  assert.equal(unlockCalls, 1);

  await Promise.resolve();
  assert.equal(unlockCalls, 2);
});

test('acquireFullscreenKeyboardLock with mode "all" calls keyboard.lock() with no arguments and unlocks on exit', async () => {
  const callArgs: Array<unknown[]> = [];
  let unlockCalls = 0;
  const keyboard = {
    lock: async (...args: unknown[]) => {
      callArgs.push(args);
    },
    unlock: () => {
      unlockCalls += 1;
    },
  };

  const release = acquireFullscreenKeyboardLock(keyboard, 'all');
  assert.equal(callArgs.length, 1);
  assert.equal(callArgs[0].length, 0);
  assert.equal(unlockCalls, 0);

  await Promise.resolve();
  assert.equal(unlockCalls, 0);

  release();
  release();
  assert.equal(unlockCalls, 1);
});

test('switching between Escape-only and full keyboard lock in fullscreen handles pending promise races safely', async () => {
  const events: string[] = [];
  const resolvers: Array<() => void> = [];
  const keyboard = {
    lock: (...args: unknown[]) => {
      events.push(args.length === 0 ? 'lock:all' : `lock:${JSON.stringify(args[0])}`);
      return new Promise<void>((resolve) => {
        resolvers.push(resolve);
      });
    },
    unlock: () => {
      events.push('unlock');
    },
  };

  const releaseEscape = acquireFullscreenKeyboardLock(keyboard, 'escape');
  assert.deepEqual(events, ['lock:["Escape"]']);

  releaseEscape();
  const releaseAll = acquireFullscreenKeyboardLock(keyboard, 'all');
  assert.deepEqual(events, ['lock:["Escape"]', 'unlock', 'lock:all']);

  resolvers[0]();
  await Promise.resolve();
  await Promise.resolve();
  assert.deepEqual(events, ['lock:["Escape"]', 'unlock', 'lock:all']);

  releaseAll();
  const releaseEscape2 = acquireFullscreenKeyboardLock(keyboard, 'escape');
  assert.deepEqual(events, ['lock:["Escape"]', 'unlock', 'lock:all', 'unlock', 'lock:["Escape"]']);

  resolvers[1]();
  await Promise.resolve();
  await Promise.resolve();
  assert.deepEqual(events, ['lock:["Escape"]', 'unlock', 'lock:all', 'unlock', 'lock:["Escape"]']);

  releaseEscape2();
  assert.deepEqual(events, ['lock:["Escape"]', 'unlock', 'lock:all', 'unlock', 'lock:["Escape"]', 'unlock']);
  resolvers[2]();
  await Promise.resolve();
  await Promise.resolve();
  assert.deepEqual(events, [
    'lock:["Escape"]',
    'unlock',
    'lock:all',
    'unlock',
    'lock:["Escape"]',
    'unlock',
    'unlock',
  ]);
});

test('stale release callback from an earlier lock does not unlock a newer active lock', () => {
  let unlockCalls = 0;
  const keyboard = {
    lock: () => Promise.resolve(),
    unlock: () => {
      unlockCalls += 1;
    },
  };

  const release1 = acquireFullscreenKeyboardLock(keyboard, 'escape');
  const release2 = acquireFullscreenKeyboardLock(keyboard, 'all');

  release1();
  assert.equal(unlockCalls, 0);

  release2();
  assert.equal(unlockCalls, 1);
});

test('acquireFullscreenKeyboardLock unlocks if release happens before lock resolves', async () => {
  let resolveLock!: () => void;
  let unlockCalls = 0;
  const release = acquireFullscreenKeyboardLock({
    lock: () => new Promise<void>((resolve) => {
      resolveLock = resolve;
    }),
    unlock: () => {
      unlockCalls += 1;
    },
  });

  release();
  assert.equal(unlockCalls, 1);

  resolveLock();
  await Promise.resolve();
  await Promise.resolve();
  assert.equal(unlockCalls, 2);
});

test('acquireFullscreenKeyboardLock handles missing, rejected, or throwing keyboard APIs safely', async () => {
  const noop1 = acquireFullscreenKeyboardLock(undefined);
  noop1();
  const noop2 = acquireFullscreenKeyboardLock({});
  noop2();

  const releaseRejected = acquireFullscreenKeyboardLock({
    lock: () => Promise.reject(new Error('not fullscreen')),
    unlock: () => {},
  });
  await new Promise((resolve) => setImmediate(resolve));
  releaseRejected();

  const releaseThrowing = acquireFullscreenKeyboardLock({
    lock: () => {
      throw new Error('sync lock failure');
    },
    unlock: () => {
      throw new Error('sync unlock failure');
    },
  });
  assert.doesNotThrow(() => releaseThrowing());
});
