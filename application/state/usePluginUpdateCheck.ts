import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { checkPluginUpdates, type PluginUpdateCandidate, type PluginUpdateCheckResult } from '../../infrastructure/services/pluginUpdateCheck';
import { netcattyBridge } from '../../infrastructure/services/netcattyBridge';

/** Automatic update checks on plugin view entry and package changes; explicit installUpdate runs only on user click. */
export function usePluginUpdateCheck(plugins: readonly NetcattyInstalledPlugin[], onUpdated?: () => Promise<unknown> | void) {
  const [result, setResult] = useState<PluginUpdateCheckResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [updatingId, setUpdatingId] = useState<string | null>(null);
  const [updateError, setUpdateError] = useState<string | null>(null);
  const pending = useRef(false);
  const updating = useRef(false);
  const mounted = useRef(false);
  const onUpdatedRef = useRef(onUpdated);
  onUpdatedRef.current = onUpdated;
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  const generation = useRef(0);
  const pluginsCount = plugins.length;
  const identityKey = useMemo(() => JSON.stringify(plugins.map((plugin) => [
    plugin.id, plugin.activeVersion, plugin.archiveSha256, plugin.source?.id,
    plugin.source?.kind, plugin.source?.origin,
  ])), [plugins]);
  const check = useCallback(async (options?: { silent?: boolean }) => {
    if (pending.current) return;
    pending.current = true;
    const current = generation.current;
    setBusy(true); setError(null); setUpdateError(null);
    if (!options?.silent) setResult(null);
    try {
      const value = await checkPluginUpdates(netcattyBridge.require());
      if (mounted.current && current === generation.current) setResult(value);
    } catch (cause) {
      if (mounted.current && current === generation.current) setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      pending.current = false;
      // This component may still be mounted with a refreshed package list.
      if (mounted.current) setBusy(false);
    }
  }, []);
  useEffect(() => {
    generation.current++;
    setResult(null);
    setError(null);
    const requests = generation;
    if (pluginsCount > 0 && netcattyBridge.get()?.listPluginCatalog) {
      void check();
    }
    return () => { requests.current++; };
  }, [identityKey, pluginsCount, check]);
  useEffect(() => {
    const invalidate = () => {
      generation.current++;
      setResult(null);
      setError(null);
    };
    const unsubscribe = netcattyBridge.get()?.onPluginContributionsChanged?.(invalidate);
    window.addEventListener('netcatty:plugin-packages-changed', invalidate);
    return () => { unsubscribe?.(); window.removeEventListener('netcatty:plugin-packages-changed', invalidate); };
  }, []);
  const installUpdate = useCallback(async (candidate: PluginUpdateCandidate, wasEnabled = false) => {
    if (updating.current) return;
    updating.current = true;
    setUpdatingId(candidate.pluginId);
    setUpdateError(null);
    try {
      const bridge = netcattyBridge.require();
      if (!bridge.listPluginCatalog || !bridge.installCatalogPlugin) throw new Error('Catalog installation unavailable');
      const catalog = await bridge.listPluginCatalog(candidate.sourceId);
      if (catalog.error || catalog.source !== 'registry') {
        throw new Error(catalog.error ?? 'Registry refresh failed');
      }
      const entry = catalog.entries.find((item) => item.id === candidate.pluginId && item.artifact);
      if (!entry) throw new Error('Published update is no longer available');
      await bridge.installCatalogPlugin(candidate.pluginId, entry.selectionToken, candidate.sourceId, candidate.sourceId);
      if (wasEnabled && bridge.setPluginEnabled) {
        await bridge.setPluginEnabled(candidate.pluginId, true);
      }
      window.dispatchEvent(new Event('netcatty:plugin-packages-changed'));
      await onUpdatedRef.current?.();
    } catch (cause) {
      if (mounted.current) setUpdateError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      updating.current = false;
      if (mounted.current) setUpdatingId(null);
    }
  }, []);
  return { result, error, busy, check, updatingId, updateError, installUpdate };
}
