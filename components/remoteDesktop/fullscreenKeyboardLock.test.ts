import assert from 'node:assert/strict';
import test from 'node:test';
import {
  acquireFullscreenEscapeLock,
  REMOTE_DESKTOP_FULLSCREEN_LOCKED_KEYS,
} from './fullscreenKeyboardLock.ts';

test('acquireFullscreenEscapeLock locks Escape and unlocks cleanly on release', async () => {
  const lockedKeys: string[][] = [];
  let unlockCalls = 0;
  const release = acquireFullscreenEscapeLock({
    lock: async (keys) => {
      lockedKeys.push(keys ?? []);
    },
    unlock: () => {
      unlockCalls += 1;
    },
  });

  assert.deepEqual(lockedKeys, [[...REMOTE_DESKTOP_FULLSCREEN_LOCKED_KEYS]]);
  assert.equal(unlockCalls, 0);

  // Release is idempotent
  release();
  release();
  assert.equal(unlockCalls, 1);

  await Promise.resolve();
  // Lock settled after release -> unlock is invoked again to avoid a leaked lock
  assert.equal(unlockCalls, 2);
});

test('acquireFullscreenEscapeLock unlocks if release happens before lock resolves', async () => {
  let resolveLock!: () => void;
  let unlockCalls = 0;
  const release = acquireFullscreenEscapeLock({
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

test('acquireFullscreenEscapeLock handles missing, rejected, or throwing keyboard APIs safely', async () => {
  const noop1 = acquireFullscreenEscapeLock(undefined);
  noop1();
  const noop2 = acquireFullscreenEscapeLock({});
  noop2();

  // Rejected lock promise must not cause an unhandled rejection
  const releaseRejected = acquireFullscreenEscapeLock({
    lock: () => Promise.reject(new Error('not fullscreen')),
    unlock: () => {},
  });
  await new Promise((resolve) => setImmediate(resolve));
  releaseRejected();

  // Synchronous throw in lock/unlock must not throw
  const releaseThrowing = acquireFullscreenEscapeLock({
    lock: () => {
      throw new Error('sync lock failure');
    },
    unlock: () => {
      throw new Error('sync unlock failure');
    },
  });
  assert.doesNotThrow(() => releaseThrowing());
});
