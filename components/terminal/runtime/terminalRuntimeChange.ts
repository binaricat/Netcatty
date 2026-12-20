/** 按稳定的终端引用订阅创建、休眠和唤醒，避免每个标签单独轮询。 */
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
