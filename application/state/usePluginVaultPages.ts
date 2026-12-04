import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { netcattyBridge } from '../../infrastructure/services/netcattyBridge';
import { activeTabStore, useIsVaultActive } from './activeTabStore';
import { collectPluginVaultPages, PLUGIN_VAULT_PAGE_PREFIX, resolvePluginVaultPage } from './pluginVaultPages';
import { usePluginContributions } from './usePluginContributions';
import { OPEN_PLUGIN_VIEW_EVENT, type OpenPluginViewDetail } from './usePluginViewLifecycle';

const CONTEXT = Object.freeze({ 'netcatty.surface': 'vault-page' });

function areStringArraysEqual(
  left: readonly string[] | undefined,
  right: readonly string[] | undefined,
): boolean {
  if (left === right) return true;
  if (!left || !right || left.length !== right.length) return false;
  for (let i = 0; i < left.length; i += 1) {
    if (left[i] !== right[i]) return false;
  }
  return true;
}

export function usePluginVaultPages({ locale, section, select }: {
  locale: string;
  section: string;
  select(section: 'hosts' | `plugin-vault:${string}`): void;
}) {
  const active = useIsVaultActive();
  const sectionRef = useRef(section);
  const focusFrame = useRef<number | null>(null);
  sectionRef.current = section;
  useEffect(() => () => { if (focusFrame.current !== null) cancelAnimationFrame(focusFrame.current); }, []);
  const contributions = usePluginContributions({ locale, context: CONTEXT });
  const pages = useMemo(() => collectPluginVaultPages(contributions.snapshot.plugins), [contributions.snapshot.plugins]);
  const [installedPluginIds, setInstalledPluginIds] = useState<readonly string[] | undefined>(undefined);
  useEffect(() => {
    const bridge = typeof window === 'undefined' ? undefined : netcattyBridge.get();
    if (!contributions.available || !bridge?.listPlugins) {
      setInstalledPluginIds((current) => (current === undefined ? current : undefined));
      return;
    }
    let cancelled = false;
    let generation = 0;
    const loadInstalled = () => {
      const requestId = ++generation;
      void bridge.listPlugins!()
        .then((plugins) => {
          if (cancelled || requestId !== generation) return;
          const next = Array.from(
            new Set(
              plugins
                .map((plugin) => plugin.id)
                .filter((id): id is string => typeof id === 'string' && id.length > 0),
            ),
          ).sort();
          setInstalledPluginIds((current) => (areStringArraysEqual(current, next) ? current : next));
        })
        .catch(() => {
          if (cancelled || requestId !== generation) return;
          setInstalledPluginIds((current) => (current === undefined ? current : undefined));
        });
    };
    loadInstalled();
    window.addEventListener('netcatty:plugin-packages-changed', loadInstalled);
    return () => {
      cancelled = true;
      window.removeEventListener('netcatty:plugin-packages-changed', loadInstalled);
    };
  }, [contributions.available, contributions.snapshot]);
  const selected = resolvePluginVaultPage(pages, section);
  const fallback = useCallback(() => {
    select('hosts');
    if (focusFrame.current !== null) cancelAnimationFrame(focusFrame.current);
    focusFrame.current = requestAnimationFrame(() => {
      focusFrame.current = null;
      if (sectionRef.current === 'hosts' && activeTabStore.getActiveTabId() === 'vault') {
        document.querySelector<HTMLButtonElement>('[data-plugin-vault-fallback]')?.focus();
      }
    });
  }, [select]);
  useEffect(() => {
    if (!contributions.loading && section.startsWith(PLUGIN_VAULT_PAGE_PREFIX) && !selected) fallback();
  }, [contributions.loading, fallback, section, selected]);
  useEffect(() => {
    const open = (event: Event) => {
      const detail = (event as CustomEvent<OpenPluginViewDetail>).detail;
      const page = pages.find((item) => item.viewId === detail?.viewId);
      if (!page) return;
      activeTabStore.setActiveTabId('vault');
      select(page.key);
    };
    window.addEventListener(OPEN_PLUGIN_VIEW_EVENT, open);
    return () => window.removeEventListener(OPEN_PLUGIN_VIEW_EVENT, open);
  }, [pages, select]);
  return { pages, selected, active, select, fallback, contributions, installedPluginIds, context: CONTEXT };
}
