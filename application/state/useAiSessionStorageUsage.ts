import { useCallback, useEffect, useRef, useState } from 'react';
import { STORAGE_KEY_AI_SESSIONS_IDB_RECOVERY } from '../../infrastructure/config/storageKeys';
import { LOCAL_STORAGE_ADAPTER_CHANGED_EVENT } from '../../infrastructure/persistence/localStorageAdapter';
import {
  deleteQuarantinedAiSessionRecords,
  getQuarantinedAiSessionIds,
  measureAiSessionStorageUsage,
  subscribeAiSessionsIdbChange,
  type AiSessionStorageUsage,
} from './aiSessionIdbStorage';

type Measurement =
  | { status: 'idle' | 'loading' | 'error' }
  | { status: 'ready'; usage: AiSessionStorageUsage };

type RemoveQuarantinedStatus =
  | { status: 'idle' }
  | { status: 'removed'; count: number }
  | { status: 'error' };

export function useAiSessionStorageUsage() {
  const [measurement, setMeasurement] = useState<Measurement>({ status: 'idle' });
  const [quarantinedIds, setQuarantinedIds] = useState<string[]>(() => getQuarantinedAiSessionIds());
  const [removingQuarantined, setRemovingQuarantined] = useState(false);
  const [removeStatus, setRemoveStatus] = useState<RemoveQuarantinedStatus>({ status: 'idle' });
  const active = useRef<AbortController | null>(null);
  const removingRef = useRef(false);
  const mountedRef = useRef(true);
  const measurementStatusRef = useRef<Measurement['status']>('idle');

  useEffect(() => {
    measurementStatusRef.current = measurement.status;
  }, [measurement.status]);

  useEffect(() => {
    mountedRef.current = true;
    const syncQuarantined = () => {
      if (!mountedRef.current) return;
      setQuarantinedIds(getQuarantinedAiSessionIds());
    };
    const handleStorage = (event: StorageEvent) => {
      if (event.key === null || event.key === STORAGE_KEY_AI_SESSIONS_IDB_RECOVERY) {
        syncQuarantined();
      }
    };
    const handleAdapterChanged = (event: Event) => {
      const key = (event as CustomEvent<{ key?: string }>).detail?.key;
      if (key === STORAGE_KEY_AI_SESSIONS_IDB_RECOVERY) {
        syncQuarantined();
      }
    };
    window.addEventListener('storage', handleStorage);
    window.addEventListener(LOCAL_STORAGE_ADAPTER_CHANGED_EVENT, handleAdapterChanged);
    const unsubscribeIdb = subscribeAiSessionsIdbChange(syncQuarantined);
    return () => {
      mountedRef.current = false;
      active.current?.abort();
      window.removeEventListener('storage', handleStorage);
      window.removeEventListener(LOCAL_STORAGE_ADAPTER_CHANGED_EVENT, handleAdapterChanged);
      unsubscribeIdb();
    };
  }, []);

  const measure = useCallback(async () => {
    if (active.current) return;
    const controller = new AbortController();
    active.current = controller;
    setMeasurement({ status: 'loading' });
    setRemoveStatus({ status: 'idle' });
    try {
      const usage = await measureAiSessionStorageUsage(controller.signal);
      if (!controller.signal.aborted && mountedRef.current) {
        setMeasurement({ status: 'ready', usage });
      }
    } catch {
      if (!controller.signal.aborted && mountedRef.current) {
        setMeasurement({ status: 'error' });
      }
    } finally {
      active.current = null;
      if (mountedRef.current) {
        setQuarantinedIds(getQuarantinedAiSessionIds());
      }
    }
  }, []);

  const removeQuarantined = useCallback(async () => {
    if (removingRef.current) return;
    removingRef.current = true;
    active.current?.abort();
    const shouldRefreshMeasurement = measurementStatusRef.current === 'ready';
    setRemovingQuarantined(true);
    setRemoveStatus({ status: 'idle' });
    try {
      const result = await deleteQuarantinedAiSessionRecords();
      if (!mountedRef.current) return;
      setQuarantinedIds(result.remainingQuarantinedIds);
      if (result.deletedIds.length > 0) {
        setRemoveStatus({ status: 'removed', count: result.deletedIds.length });
      }
      if (shouldRefreshMeasurement) {
        // Refresh the displayed usage without clearing the removal confirmation.
        const controller = new AbortController();
        active.current = controller;
        setMeasurement({ status: 'loading' });
        try {
          const usage = await measureAiSessionStorageUsage(controller.signal);
          if (!controller.signal.aborted && mountedRef.current) {
            setMeasurement({ status: 'ready', usage });
          }
        } catch {
          if (!controller.signal.aborted && mountedRef.current) {
            setMeasurement({ status: 'error' });
          }
        } finally {
          active.current = null;
        }
      }
    } catch {
      if (mountedRef.current) {
        setRemoveStatus({ status: 'error' });
      }
    } finally {
      removingRef.current = false;
      if (mountedRef.current) {
        setRemovingQuarantined(false);
        setQuarantinedIds(getQuarantinedAiSessionIds());
      }
    }
  }, []);

  return {
    measurement,
    measure,
    quarantinedIds,
    removingQuarantined,
    removeStatus,
    removeQuarantined,
  };
}
