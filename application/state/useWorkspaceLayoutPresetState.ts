import { useCallback, useEffect, useState } from 'react';

import {
  collectSidePanelPanes,
  getFocusedSidePanelPane,
  type SidePanelLayout,
  type SidePanelTool,
} from '../../domain/sidePanelLayout';
import {
  shouldAutoOpenSftpForHost,
  type AutoOpenSftpHost,
  type AutoOpenSftpHostOptions,
} from '../../domain/terminalSidePanelAutoOpen';
import {
  createWorkspaceLayoutPreset,
  rekeySidePanelLayout,
  withoutUnavailableSidePanelTools,
} from '../../domain/workspaceLayoutPreset';
import { STORAGE_KEY_WORKSPACE_LAYOUT_PRESET } from '../../infrastructure/config/storageKeys';
import { LOCAL_STORAGE_ADAPTER_CHANGED_EVENT } from '../../infrastructure/persistence/localStorageAdapter';
import {
  clearWorkspaceLayoutPreset,
  readWorkspaceLayoutPreset,
  writeWorkspaceLayoutPreset,
} from './workspaceLayoutPresetStore';

/** Protocols whose sessions can actually serve an SFTP pane. */
function canServeSftp(protocol: string): boolean {
  return protocol === 'local' || protocol === 'ssh' || protocol === 'mosh';
}

export type ResolvedWorkspaceLayoutPreset = {
  layout: SidePanelLayout;
  focusedTool: SidePanelTool;
  /** Connection protocol used for availability filtering (`session.protocol ?? 'ssh'`). */
  protocol: string;
};

export type ResolveWorkspaceLayoutPresetOptions = {
  host?: AutoOpenSftpHost | null;
  remoteSshVersion?: string;
  deviceClass?: AutoOpenSftpHostOptions['deviceClass'];
};

/**
 * Application boundary for the saved default workspace side panel layout.
 * Owns the preset persistence lifecycle (read, validate, write) so UI
 * components consume handlers instead of touching the store directly.
 */
export function useWorkspaceLayoutPresetState() {
  const [hasSavedDefaultLayout, setHasSavedDefaultLayout] = useState<boolean>(
    () => readWorkspaceLayoutPreset() !== null,
  );

  useEffect(() => {
    const target = (typeof window !== 'undefined' ? window : globalThis) as typeof globalThis & {
      addEventListener?: (type: string, listener: EventListener) => void;
      removeEventListener?: (type: string, listener: EventListener) => void;
    };
    if (typeof target.addEventListener !== 'function') return;

    const sync = (changedKey?: string | null) => {
      if (changedKey && changedKey !== STORAGE_KEY_WORKSPACE_LAYOUT_PRESET) return;
      setHasSavedDefaultLayout(readWorkspaceLayoutPreset() !== null);
    };
    const onAdapterChange = (event: Event) => {
      sync((event as CustomEvent<{ key?: string }>).detail?.key ?? null);
    };
    const onStorage = (event: Event) => {
      sync((event as StorageEvent).key ?? null);
    };

    target.addEventListener(LOCAL_STORAGE_ADAPTER_CHANGED_EVENT, onAdapterChange);
    target.addEventListener('storage', onStorage);
    return () => {
      target.removeEventListener?.(LOCAL_STORAGE_ADAPTER_CHANGED_EVENT, onAdapterChange);
      target.removeEventListener?.('storage', onStorage);
    };
  }, []);

  /**
   * Resolve the saved default preset into a fresh layout for a newly
   * connected session. Panes the session cannot serve (SFTP/Browser on non-file
   * protocols, and default SFTP auto-open on network devices) are pruned, and
   * ids are rekeyed so several workspaces can run the same preset in parallel.
   * Returns null when there is no preset or nothing survives availability filtering.
   */
  const resolveDefaultLayoutForSession = useCallback(
    (
      session: { protocol?: string | null; autoOpenSidePanel?: 'sftp' },
      options?: ResolveWorkspaceLayoutPresetOptions,
    ): ResolvedWorkspaceLayoutPreset | null => {
      const preset = readWorkspaceLayoutPreset();
      if (!preset) return null;

      const proto = session.protocol ?? 'ssh';
      const sftpTransportSupported = canServeSftp(proto);
      const allowSftp = sftpTransportSupported && (
        proto === 'local'
        || shouldAutoOpenSftpForHost(options?.host, {
          explicitAutoOpen: session.autoOpenSidePanel === 'sftp',
          remoteSshVersion: options?.remoteSshVersion,
          deviceClass: options?.deviceClass,
        })
      );
      const usable = withoutUnavailableSidePanelTools(
        preset.layout,
        (tool) => {
          if (tool === 'sftp') return allowSftp;
          if (tool === 'browser') return sftpTransportSupported;
          return true;
        },
      );
      if (!usable) return null;

      const layout = rekeySidePanelLayout(usable, () => crypto.randomUUID());
      return { layout, focusedTool: getFocusedSidePanelPane(layout).tool, protocol: proto };
    },
    [],
  );

  const hasDefaultLayoutSftpPane = useCallback((): boolean => {
    const preset = readWorkspaceLayoutPreset();
    if (!preset) return false;
    return collectSidePanelPanes(preset.layout.root).some((pane) => pane.tool === 'sftp');
  }, []);

  /** Validate and persist a live layout as the default. False when invalid or the write failed. */
  const saveWorkspaceLayoutAsDefault = useCallback((layout: SidePanelLayout): boolean => {
    const preset = createWorkspaceLayoutPreset(layout);
    if (!preset) return false;
    const saved = writeWorkspaceLayoutPreset(preset);
    if (saved) setHasSavedDefaultLayout(true);
    return saved;
  }, []);

  const clearWorkspaceLayoutAsDefault = useCallback((): void => {
    clearWorkspaceLayoutPreset();
    setHasSavedDefaultLayout(false);
  }, []);

  return {
    hasSavedDefaultLayout,
    resolveDefaultLayoutForSession,
    hasDefaultLayoutSftpPane,
    saveWorkspaceLayoutAsDefault,
    clearWorkspaceLayoutAsDefault,
  };
}
