export interface NavigatorKeyboardLike {
  lock?: (keyCodes?: string[]) => Promise<void>;
  unlock?: () => void;
}

type FullscreenKeyboardLockMode = 'escape' | 'all';

const latestLocks = new WeakMap<NavigatorKeyboardLike, symbol>();

/** 同一窗口切换接管范围时，仅最新的锁可以解锁或回退到 Escape。 */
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
      // 离开全屏时浏览器可能已经释放键盘。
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
