import { createContext, useContext, useEffect, useRef } from "react";

// Hosts without views.visibility never send hide notifications.
export const ViewVisibility = createContext(true);

/** Whether this view instance is selected. Other views can remain active. */
export function useViewVisible(): boolean {
  return useContext(ViewVisibility);
}

/**
 * Refresh immediately when shown, then periodically. Pass null to disable.
 * A pending refresh can finish after hide. Never overlap calls, replay missed
 * ticks or postpone background work such as saves, retries or alarms.
 */
export function useVisibleInterval(refresh: () => void | Promise<void>, delayMs: number | null): void {
  const visible = useViewVisible();
  const current = useRef(refresh);
  current.current = refresh;
  const busy = useRef(false);
  const resume = useRef<(() => void) | null>(null);
  useEffect(() => {
    if (!visible || delayMs === null || !Number.isInteger(delayMs) || delayMs <= 0 || delayMs > 2147483647) return;
    function finished() {
      busy.current = false;
      const next = resume.current;
      resume.current = null;
      next?.();
    }
    function tick() {
      if (busy.current) return;
      busy.current = true;
      try {
        const pending = current.current();
        if (pending) {
          Promise.resolve(pending).then(finished, error => { finished(); console.error(error); });
          return;
        }
      } catch (error) {
        console.error(error);
      }
      finished();
    }
    if (busy.current) resume.current = tick;
    else tick();
    const timer = setInterval(tick, delayMs);
    return () => {
      resume.current = null;
      clearInterval(timer);
    };
  }, [visible, delayMs]);
}
