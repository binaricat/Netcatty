import { useEffect, useMemo, useRef, useState } from 'react';
import {
  fetchProviderModelCatalog,
  providerModelCacheKey,
  readCachedProviderModelCatalog,
  seedProviderModelCatalog,
} from '../../infrastructure/ai/cattyProviderModels';
import type { ComposerPickerModel } from '../../infrastructure/ai/composerPicker';
import { PROVIDER_PRESETS, resolveProviderDiscoveryStyle, type ProviderConfig } from '../../infrastructure/ai/types';
import { getFetchBridge } from '../settings/tabs/ai/types';

export interface ProviderModelCatalog {
  models: ComposerPickerModel[];
  fetched: boolean;
  loading: boolean;
  error?: string;
}

// The visible chat and its picker can mount at the same time.
const pending = new Map<string, ReturnType<typeof fetchProviderModelCatalog>>();

export function useProviderModelCatalog(
  provider: ProviderConfig | undefined,
  enabled: boolean,
  selectedModelId?: string,
  onContextWindow?: (providerId: string, modelId: string, limit: number) => void,
): ProviderModelCatalog {
  const cacheKey = provider && enabled ? providerModelCacheKey(provider) : '';
  const providerRef = useRef(provider);
  providerRef.current = provider;
  const seed = useMemo(
    () => {
      if (!cacheKey) return { models: [], fetched: false };
      const current = providerRef.current;
      return current ? seedProviderModelCatalog(current) : { models: [], fetched: false };
    },
    [cacheKey],
  );
  const [catalog, setCatalog] = useState<Omit<ProviderModelCatalog, 'loading'> & { cacheKey: string }>(() => {
    const current = providerRef.current;
    const hit = current && enabled ? readCachedProviderModelCatalog(current) : null;
    return hit ? { cacheKey, models: hit, fetched: true } : { cacheKey, ...seed };
  });
  const [loading, setLoading] = useState(() => {
    const current = providerRef.current;
    return Boolean(enabled && current && !readCachedProviderModelCatalog(current));
  });

  useEffect(() => {
    const current = providerRef.current;
    if (!enabled || !current) {
      setCatalog({ cacheKey, models: [], fetched: false });
      setLoading(false);
      return;
    }

    const hit = readCachedProviderModelCatalog(current);
    if (hit) {
      setCatalog((prev) => (
        prev.cacheKey === cacheKey && prev.models === hit ? prev : { cacheKey, models: hit, fetched: true }
      ));
      setLoading(false);
      return;
    }

    let cancelled = false;
    setCatalog({ cacheKey, ...seedProviderModelCatalog(current) });
    setLoading(true);
    let request = pending.get(cacheKey);
    if (!request) {
      request = fetchProviderModelCatalog(current, getFetchBridge()).finally(() => pending.delete(cacheKey));
      pending.set(cacheKey, request);
    }
    void request.then((next) => {
      if (cancelled) return;
      setCatalog({ cacheKey, ...next });
      setLoading(false);
    });

    return () => {
      cancelled = true;
    };
  }, [cacheKey, enabled]);

  useEffect(() => {
    if (!enabled || !provider || !selectedModelId || !onContextWindow
      || catalog.cacheKey !== cacheKey || !catalog.fetched) return;
    const limit = catalog.models.find(model => model.id === selectedModelId)?.contextWindow;
    if (limit != null && limit !== provider.modelContextWindows?.[selectedModelId]) {
      onContextWindow(provider.id, selectedModelId, limit);
    }
  }, [enabled, provider, selectedModelId, onContextWindow, cacheKey, catalog]);

  // The previous provider's catalog can still be in state before the effect runs.
  if (catalog.cacheKey !== cacheKey) return { ...seed, loading: Boolean(cacheKey) };
  return {
    models: catalog.models.length > 0 ? catalog.models : seed.models,
    fetched: catalog.fetched,
    loading,
    error: catalog.error,
  };
}

/** Existing relay configurations may never have opened the model picker. */
export function useActiveRelayContextWindow(
  provider: ProviderConfig | undefined,
  modelId: string,
  onContextWindow: (providerId: string, modelId: string, limit: number) => void,
) {
  const enabled = Boolean(provider?.enabled && provider.apiKey && provider.baseURL && modelId
    && provider.modelContextWindows?.[modelId] == null
    && provider.baseURL.replace(/\/+$/, '') !== PROVIDER_PRESETS[provider.providerId]?.defaultBaseURL
    && resolveProviderDiscoveryStyle(provider) === 'openai');
  useProviderModelCatalog(provider, enabled, modelId, onContextWindow);
}
