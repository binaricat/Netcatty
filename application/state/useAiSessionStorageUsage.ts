import { useEffect, useRef, useState } from 'react';
import { measureAiSessionStorageUsage, type AiSessionStorageUsage } from './aiSessionIdbStorage';

type Measurement =
  | { status: 'idle' | 'loading' | 'error' }
  | { status: 'ready'; usage: AiSessionStorageUsage };

export function useAiSessionStorageUsage() {
  const [measurement, setMeasurement] = useState<Measurement>({ status: 'idle' });
  const active = useRef<AbortController | null>(null);
  useEffect(() => () => active.current?.abort(), []);

  async function measure() {
    if (active.current) return;
    const controller = new AbortController();
    active.current = controller;
    setMeasurement({ status: 'loading' });
    try {
      const usage = await measureAiSessionStorageUsage(controller.signal);
      if (!controller.signal.aborted) setMeasurement({ status: 'ready', usage });
    } catch {
      if (!controller.signal.aborted) setMeasurement({ status: 'error' });
    } finally {
      active.current = null;
    }
  }

  return { measurement, measure };
}
