// React runs passive effects before a remote frame can arrive. Defer their
// first execution until newly attached refs have been measured in this view.
// React still owns effect invocation, error handling and cleanup.
import { createContext, useContext, useEffect, useReducer } from 'react';

import { viewEvents } from './view-events.mjs';

export const FirstLayout = createContext(null);

export function firstLayout(clipboard) {
  const pending = new Set();
  const waiting = new Set();
  let timer;
  function clear() {
    if (timer !== undefined) clearTimeout(timer);
    timer = undefined;
  }
  function ready() {
    clear();
    pending.clear();
    const notify = [...waiting];
    waiting.clear();
    for (const retry of notify) retry();
  }
  return {
    events: viewEvents(clipboard),
    attach(handle) {
      pending.add(handle);
    },
    measured(handle) {
      if (pending.delete(handle) && !pending.size) ready();
    },
    detach(handle) {
      if (pending.delete(handle) && !pending.size && waiting.size) {
        // During unmount, let React unsubscribe the removed effects first.
        queueMicrotask(() => {
          if (!pending.size) ready();
        });
      }
    },
    wait(retry) {
      if (!pending.size) return;
      waiting.add(retry);
      // A clipped or parked view may not paint. Don't strand its effects.
      timer ??= setTimeout(ready, 250);
      return () => {
        waiting.delete(retry);
        if (!waiting.size) clear();
      };
    },
  };
}

export function useSourceEffect(effect, dependencies) {
  const frame = useContext(FirstLayout);
  const [revision, retry] = useReducer((n) => n + 1, 0);
  useEffect(
    () => {
      if (!frame) return effect();
      const unsubscribe = frame.wait(retry);
      if (unsubscribe) return unsubscribe;
      const cleanup = frame.events.run(effect);
      if (typeof cleanup === 'function') return () => frame.events.run(cleanup);
    },
    dependencies == null ? undefined : [revision, ...dependencies],
  );
}
