/** Subscribe via a stable terminal ref to avoid polling per tab. */
const runtimeListeners = new WeakMap<object, Set<() => void>>();

export function subscribeTerminalRuntimeChange(
  termRef: object,
  listener: () => void,
): () => void {
  let listeners = runtimeListeners.get(termRef);
  if (!listeners) {
    listeners = new Set();
    runtimeListeners.set(termRef, listeners);
  }
  listeners.add(listener);
  return () => {
    if (listeners.delete(listener) && listeners.size === 0) runtimeListeners.delete(termRef);
  };
}

export function notifyTerminalRuntimeChanged(termRef: object): void {
  const listeners = runtimeListeners.get(termRef);
  if (!listeners) return;
  for (const listener of [...listeners]) {
    listener();
  }
}
