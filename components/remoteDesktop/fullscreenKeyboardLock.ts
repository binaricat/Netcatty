export interface NavigatorKeyboardLike {
  lock?: (keyCodes?: string[]) => Promise<void>;
  unlock?: () => void;
}

type FullscreenKeyboardLockMode = 'escape' | 'all';

const latestLocks = new WeakMap<NavigatorKeyboardLike, symbol>();

/** Only the latest lock in the window can unlock or fall back to Escape. */
export function acquireFullscreenKeyboardLock(
  keyboard: NavigatorKeyboardLike | null | undefined,
  mode: FullscreenKeyboardLockMode = 'escape',
): () => void {
  if (!keyboard?.lock) return () => {};

  const id = Symbol();
  latestLocks.set(keyboard, id);
  let released = false;
  const unlock = () => {
    if (latestLocks.get(keyboard) !== id) return;
    try {
      keyboard.unlock?.();
    } catch {
      // The browser may have unlocked the keyboard on fullscreen exit.
    }
  };

  const lock = async (scope: FullscreenKeyboardLockMode) => {
    try {
      if (scope === 'all') await keyboard.lock();
      else await keyboard.lock(['Escape']);
      if (released) unlock();
    } catch {
      if (scope === 'all' && !released && latestLocks.get(keyboard) === id) {
        await lock('escape');
      }
    }
  };
  void lock(mode);

  return () => {
    if (released) return;
    released = true;
    unlock();
  };
}
